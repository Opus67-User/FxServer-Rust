use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use axum::{
    body::Bytes,
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode},
};
use mlua::{Error, Function, Lua, LuaString, MultiValue, Table, Value, WeakLua};
use tokio::sync::{Notify, mpsc, oneshot};

use super::references::{References, RetainedReference};
use crate::scripting::scheduler;
use crate::server::resource_http::{Request, RequestLimits};

pub(super) const HASH: i64 = 0xf5c6_330c;
const RESPONSE_BYTES: usize = 8 * 1024 * 1024;
const MAX_PENDING: usize = 256;
const DEADLINE: Duration = Duration::from_secs(30);

#[derive(Default)]
pub(in crate::scripting) struct Handlers {
    limits: RefCell<RequestLimits>,
    registered: RefCell<HashMap<String, Rc<RetainedReference>>>,
    requests: RefCell<Vec<ActiveRequest>>,
    pub(in crate::scripting) body_ready: Arc<Notify>,
}

#[derive(Default)]
struct RequestCallbacks {
    data: Option<Function>,
    cancel: Option<Function>,
}

struct ActiveRequest {
    resource: String,
    lua: WeakLua,
    callbacks: Rc<RefCell<RequestCallbacks>>,
    response: Rc<RefCell<Output>>,
    input: Option<oneshot::Receiver<Option<Bytes>>>,
    data: Option<Bytes>,
    expires: Instant,
}

struct Output {
    head: Option<oneshot::Sender<Option<(StatusCode, HeaderMap)>>>,
    stream: Option<mpsc::UnboundedSender<Bytes>>,
    bytes: usize,
}

impl Output {
    fn is_closed(&self) -> bool {
        self.stream
            .as_ref()
            .is_none_or(mpsc::UnboundedSender::is_closed)
    }

    fn send_head(&mut self, status: StatusCode, headers: HeaderMap) {
        if let Some(head) = self.head.take() {
            let _ = head.send(Some((status, headers)));
        }
    }

    fn write(&mut self, chunk: Option<LuaString>) -> mlua::Result<()> {
        self.send_head(StatusCode::OK, HeaderMap::new());
        if let Some(chunk) = chunk {
            let chunk = chunk.as_bytes();
            if chunk.len() > RESPONSE_BYTES - self.bytes {
                self.stream.take();
                return Err(Error::runtime("HTTP response exceeds the script limit"));
            }
            if !chunk.is_empty()
                && let Some(stream) = &self.stream
            {
                self.bytes += chunk.len();
                let _ = stream.send(Bytes::copy_from_slice(&chunk));
            }
        }
        Ok(())
    }

    fn close(&mut self, status: StatusCode) {
        self.send_head(status, HeaderMap::new());
        self.stream.take();
    }
}

impl Handlers {
    pub(in crate::scripting) fn match_name(&self, name: &str) -> Option<String> {
        let registered = self.registered.borrow();
        let mut matches = registered
            .keys()
            .filter(|key| key.eq_ignore_ascii_case(name));
        let first = matches.next()?;
        matches.next().is_none().then(|| first.clone())
    }

    pub(in crate::scripting) fn remove_resource(&self, resource: &str) {
        self.limits.borrow_mut().remove(resource);
        self.registered.borrow_mut().remove(resource);
        self.requests.borrow_mut().retain(|request| {
            if request.resource == resource {
                request
                    .response
                    .borrow_mut()
                    .close(StatusCode::SERVICE_UNAVAILABLE);
                false
            } else {
                true
            }
        });
    }

    pub(in crate::scripting) fn pending(&self) -> bool {
        !self.requests.borrow().is_empty()
    }

    pub(in crate::scripting) fn start(
        &self,
        request: Request,
        references: &Rc<References>,
        started: bool,
        state: &crate::config::SharedStartupState,
    ) -> mlua::Result<()> {
        if started
            && !self.limits.borrow_mut().allow(
                &request.resource,
                request.address.ip(),
                &crate::config::StartupState::read(state),
                Instant::now(),
            )
        {
            let mut headers = HeaderMap::new();
            headers.insert(
                axum::http::header::CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            );
            let _ = request
                .chunks
                .send(Bytes::from_static(b"Rate limit exceeded."));
            let _ = request
                .head
                .send(Some((StatusCode::TOO_MANY_REQUESTS, headers)));
            return Ok(());
        }
        let handler = self.registered.borrow().get(&request.resource).cloned();
        let Some((lua, handler)) = handler
            .as_ref()
            .map(|reference| reference.resolve())
            .transpose()?
            .flatten()
        else {
            let response = started.then(|| {
                let mut headers = HeaderMap::new();
                headers.insert(
                    axum::http::header::CONTENT_TYPE,
                    HeaderValue::from_static("text/plain; charset=utf-8"),
                );
                let _ = request.chunks.send(Bytes::from_static(b"Not found."));
                (StatusCode::NOT_FOUND, headers)
            });
            let _ = request.head.send(response);
            return Ok(());
        };
        let mut output = Output {
            head: Some(request.head),
            stream: Some(request.chunks),
            bytes: 0,
        };
        if self.requests.borrow().len() >= MAX_PENDING {
            output.close(StatusCode::SERVICE_UNAVAILABLE);
            return Ok(());
        }
        let output = Rc::new(RefCell::new(output));
        let callbacks = Rc::new(RefCell::new(RequestCallbacks::default()));
        let headers = lua.create_table_with_capacity(0, request.headers.len())?;
        for (name, value) in request.headers.iter() {
            headers.raw_set(name.as_str(), lua.create_string(value.as_bytes())?)?;
        }
        let input = lua.create_table_with_capacity(0, 6)?;
        input.raw_set("headers", headers)?;
        input.raw_set("method", request.method)?;
        input.raw_set("address", request.address.to_string())?;
        input.raw_set("path", request.path)?;
        let register = callbacks.clone();
        let ready = Arc::clone(&self.body_ready);
        input.raw_set(
            "setDataHandler",
            lua.create_function(move |_, callback: Function| {
                register.borrow_mut().data = Some(callback);
                ready.notify_one();
                Ok(())
            })?,
        )?;
        let register = callbacks.clone();
        input.raw_set(
            "setCancelHandler",
            lua.create_function(move |_, callback: Function| {
                register.borrow_mut().cancel = Some(callback);
                Ok(())
            })?,
        )?;
        let output_table = response_table(&lua, &output)?;
        schedule(
            &lua,
            references,
            handler,
            MultiValue::from_vec(vec![Value::Table(input), Value::Table(output_table)]),
            &output,
        );
        if !output.borrow().is_closed() {
            self.requests.borrow_mut().push(ActiveRequest {
                resource: request.resource,
                lua: lua.weak(),
                callbacks,
                response: output,
                input: Some(request.body),
                data: None,
                expires: Instant::now() + DEADLINE,
            });
        }
        Ok(())
    }

    pub(in crate::scripting) fn poll(&self, references: &Rc<References>, now: Instant) {
        let pending = self.requests.take();
        self.requests.replace(
            pending
                .into_iter()
                .filter_map(|mut request| {
                    let Some(lua) = request.lua.try_upgrade() else {
                        request
                            .response
                            .borrow_mut()
                            .close(StatusCode::SERVICE_UNAVAILABLE);
                        return None;
                    };
                    let invalid_input =
                        match request.input.as_mut().map(oneshot::Receiver::try_recv) {
                            Some(Ok(Some(data))) => {
                                request.input.take();
                                request.data = Some(data);
                                false
                            }
                            Some(Ok(None) | Err(oneshot::error::TryRecvError::Closed)) => true,
                            _ => false,
                        };
                    request.response.borrow().stream.as_ref()?;
                    if invalid_input
                        || request.response.borrow().is_closed()
                        || now >= request.expires
                    {
                        let callback = request.callbacks.borrow_mut().cancel.take();
                        if let Some(callback) = callback {
                            schedule(
                                &lua,
                                references,
                                callback,
                                MultiValue::new(),
                                &request.response,
                            );
                        }
                        request
                            .response
                            .borrow_mut()
                            .close(StatusCode::GATEWAY_TIMEOUT);
                        return None;
                    }
                    let callback = request
                        .data
                        .as_ref()
                        .and_then(|_| request.callbacks.borrow_mut().data.take());
                    if let Some(callback) = callback {
                        let body = request.data.take().expect("checked request body");
                        match lua.create_string(body) {
                            Ok(body) => schedule(
                                &lua,
                                references,
                                callback,
                                MultiValue::from_vec(vec![Value::String(body)]),
                                &request.response,
                            ),
                            Err(error) => {
                                eprintln!("HTTP request body could not be delivered: {error:#}");
                                request
                                    .response
                                    .borrow_mut()
                                    .close(StatusCode::INTERNAL_SERVER_ERROR);
                            }
                        }
                    }
                    let open = !request.response.borrow().is_closed();
                    open.then_some(request)
                })
                .collect(),
        );
    }
}

fn schedule(
    lua: &Lua,
    references: &Rc<References>,
    callback: Function,
    args: MultiValue,
    reply: &Rc<RefCell<Output>>,
) {
    scheduler::reset_budget(lua);
    let response = reply.clone();
    let finish = move |result: mlua::Result<MultiValue>| {
        if let Err(error) = result {
            eprintln!("Resource HTTP callback failed: {error:#}");
            response
                .borrow_mut()
                .close(StatusCode::INTERNAL_SERVER_ERROR);
        }
    };
    match references.start_callback(lua, None, callback, args, finish.clone()) {
        Ok(Some(result)) => finish(result),
        Ok(None) => {}
        Err(error) => finish(Err(error)),
    }
}

fn response_table(lua: &Lua, response: &Rc<RefCell<Output>>) -> mlua::Result<Table> {
    let table = lua.create_table_with_capacity(0, 3)?;
    let writer = response.clone();
    table.raw_set(
        "write",
        lua.create_function(move |_, chunk: LuaString| writer.borrow_mut().write(Some(chunk)))?,
    )?;
    let writer = response.clone();
    table.raw_set(
        "send",
        lua.create_function(move |_, chunk: Option<LuaString>| {
            let mut writer = writer.borrow_mut();
            let result = writer.write(chunk);
            writer.stream.take();
            result
        })?,
    )?;
    let writer = response.clone();
    table.raw_set(
        "writeHead",
        lua.create_function(move |_, (code, fields): (u16, Option<Table>)| {
            let status = StatusCode::from_u16(code).map_err(Error::external)?;
            let mut headers = HeaderMap::new();
            if let Some(fields) = fields {
                for pair in fields.pairs::<LuaString, Value>() {
                    let (name, value) = pair?;
                    let name = HeaderName::from_bytes(&name.as_bytes()).map_err(Error::external)?;
                    if let Value::Table(values) = value {
                        for value in values.sequence_values::<LuaString>() {
                            headers.append(
                                &name,
                                HeaderValue::from_bytes(&value?.as_bytes())
                                    .map_err(Error::external)?,
                            );
                        }
                    } else if let Value::String(value) = value {
                        headers.append(
                            name,
                            HeaderValue::from_bytes(&value.as_bytes()).map_err(Error::external)?,
                        );
                    } else {
                        return Err(Error::runtime(
                            "HTTP response header values must be strings or arrays of strings",
                        ));
                    }
                }
            }
            writer.borrow_mut().send_head(status, headers);
            Ok(())
        })?,
    )?;
    Ok(table)
}

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    name: &str,
    handlers: &Rc<Handlers>,
    references: &Rc<References>,
    get_reference: &Function,
) -> mlua::Result<Function> {
    let name = name.to_owned();
    let handlers = handlers.clone();
    let references = references.clone();
    let raw = lua.create_function(move |_, reference: Option<LuaString>| {
        if let Some(reference) = reference
            && let Some(reference) = references.retain(&reference.as_bytes())?
        {
            handlers
                .registered
                .borrow_mut()
                .insert(name.clone(), Rc::new(reference));
        } else {
            handlers.registered.borrow_mut().remove(&name);
        }
        Ok(())
    })?;
    let named = lua
        .load("local raw, ref = ...; return function(callback) return raw(ref(callback)) end")
        .call::<Function>((raw.clone(), get_reference.clone()))?;
    globals.raw_set("SetHttpHandler", named)?;
    Ok(raw)
}
