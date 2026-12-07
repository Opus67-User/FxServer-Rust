use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use curl::easy::{Easy2, Handler, List, WriteError};
use mlua::{Error, Function, Lua, LuaString, Table, Value, WeakLua};
use serde::Deserialize;
use tokio::{sync::mpsc, task::AbortHandle};

use super::{arguments::c_string, events::Events};
use crate::scripting::{messagepack, scheduler};

pub(super) const JSON_HASH: i64 = 0x8e8c_c653;
pub(super) const OBJECT_HASH: i64 = 0x6b17_1e87;
const EVENT: &[u8] = b"__cfx_internal:httpResponse";
const MAX_REQUESTS: usize = 64;
const BYTE_LIMIT: usize = 8 * 1024 * 1024;

#[derive(Default)]
pub(in crate::scripting) struct Requests {
    sequence: Cell<i32>,
    active: RefCell<BTreeMap<i32, Pending>>,
}

struct Pending {
    owner: String,
    lua: WeakLua,
    canceled: Arc<AtomicBool>,
    task: AbortHandle,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.canceled.store(true, Ordering::Relaxed);
        self.task.abort();
    }
}

pub(in crate::scripting) struct Completed {
    token: i32,
    response: Response,
}

struct Response {
    status: u32,
    body: Option<Vec<u8>>,
    headers: BTreeMap<Vec<u8>, Vec<Vec<u8>>>,
    error: Option<Vec<u8>>,
}

impl Response {
    fn error(status: u32, message: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            body: None,
            headers: BTreeMap::new(),
            error: Some(message.into()),
        }
    }

    fn values(self, lua: &Lua, token: i32) -> mlua::Result<[Value; 5]> {
        let headers = lua.create_table_with_capacity(0, self.headers.len())?;
        for (name, values) in self.headers {
            let name = lua.create_string(name)?;
            if let [value] = values.as_slice() {
                headers.raw_set(name, lua.create_string(value)?)?;
            } else {
                let values = values.into_iter().map(|value| lua.create_string(value));
                headers.raw_set(
                    name,
                    lua.create_sequence_from(values.collect::<mlua::Result<Vec<_>>>()?)?,
                )?;
            }
        }
        let string = |bytes: Option<Vec<u8>>| {
            bytes
                .map(|value| lua.create_string(value).map(Value::String))
                .transpose()
                .map(|value| value.unwrap_or(Value::Nil))
        };
        Ok([
            Value::Integer(i64::from(token)),
            Value::Integer(i64::from(self.status)),
            string(self.body)?,
            Value::Table(headers),
            string(self.error)?,
        ])
    }
}

#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct JsonRequest {
    url: String,
    method: String,
    data: String,
    headers: BTreeMap<String, String>,
    follow_location: bool,
}

impl Default for JsonRequest {
    fn default() -> Self {
        Self {
            url: String::new(),
            method: "GET".to_owned(),
            data: String::new(),
            headers: BTreeMap::new(),
            follow_location: true,
        }
    }
}

struct Request {
    url: String,
    method: String,
    data: Vec<u8>,
    headers: BTreeMap<String, String>,
    follow_location: bool,
}

impl From<JsonRequest> for Request {
    fn from(value: JsonRequest) -> Self {
        Self {
            url: value.url,
            method: value.method,
            data: value.data.into_bytes(),
            headers: value.headers,
            follow_location: value.follow_location,
        }
    }
}

impl Request {
    fn decode(value: Table) -> mlua::Result<Self> {
        let headers = match value.raw_get::<Value>("headers")? {
            Value::Table(fields) if fields.raw_len() == 0 => fields
                .pairs::<String, String>()
                .collect::<mlua::Result<BTreeMap<_, _>>>(
            )?,
            _ => BTreeMap::new(),
        };
        Ok(Self {
            url: value.raw_get::<Option<String>>("url")?.unwrap_or_default(),
            method: value
                .raw_get::<Option<String>>("method")?
                .unwrap_or_else(|| "GET".to_owned()),
            data: value
                .raw_get::<Option<LuaString>>("data")?
                .map_or_else(Vec::new, |data| data.as_bytes().to_vec()),
            headers,
            follow_location: value
                .raw_get::<Option<bool>>("followLocation")?
                .unwrap_or_default(),
        })
    }
}

impl Requests {
    fn submit(
        &self,
        lua: &Lua,
        owner: &str,
        request: Request,
        sender: &mpsc::UnboundedSender<Completed>,
    ) -> i32 {
        if self.active.borrow().len() >= MAX_REQUESTS || request.data.len() > BYTE_LIMIT {
            return -1;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return -1;
        };
        let token = self.sequence.get();
        let Some(next) = token.checked_add(1) else {
            return -1;
        };
        self.sequence.set(next);
        let canceled = Arc::new(AtomicBool::new(false));
        let flag = canceled.clone();
        let sender = sender.clone();
        let task = runtime
            .spawn_blocking(move || {
                let response = transfer(request, &flag);
                if !flag.load(Ordering::Relaxed) {
                    let _ = sender.send(Completed { token, response });
                }
            })
            .abort_handle();
        self.active.borrow_mut().insert(
            token,
            Pending {
                owner: owner.to_owned(),
                lua: lua.weak(),
                canceled,
                task,
            },
        );
        token
    }

    pub(in crate::scripting) fn complete(
        &self,
        reply: Completed,
        events: &Events,
    ) -> mlua::Result<()> {
        let pending = self.active.borrow_mut().remove(&reply.token);
        if let Some(pending) = pending
            && let Some(lua) = pending.lua.try_upgrade()
        {
            let values = reply.response.values(&lua, reply.token)?;
            scheduler::reset_budget(&lua);
            events.trigger_owned(EVENT, &pending.owner, values)?;
        }
        Ok(())
    }

    pub(in crate::scripting) fn remove_resource(&self, resource: &str) {
        self.active
            .borrow_mut()
            .retain(|_, pending| pending.owner != resource);
    }
}

struct Receiver<'a> {
    canceled: &'a AtomicBool,
    body: Vec<u8>,
    headers: BTreeMap<Vec<u8>, Vec<Vec<u8>>>,
    header_bytes: usize,
}

impl Handler for Receiver<'_> {
    fn write(&mut self, data: &[u8]) -> Result<usize, WriteError> {
        if data.len() > BYTE_LIMIT - self.body.len() {
            return Ok(0);
        }
        self.body.extend_from_slice(data);
        Ok(data.len())
    }

    fn header(&mut self, header: &[u8]) -> bool {
        if header.starts_with(b"HTTP/") {
            self.headers.clear();
            self.body.clear();
        }
        self.header_bytes += header.len();
        if self.header_bytes > 128 * 1024 {
            return false;
        }
        if let Some(index) = header.iter().position(|byte| *byte == b':') {
            let name = header[..index].trim_ascii().to_owned();
            let value = header[index + 1..].trim_ascii().to_owned();
            self.headers.entry(name).or_default().push(value);
        }
        true
    }

    fn progress(&mut self, _: f64, _: f64, _: f64, _: f64) -> bool {
        !self.canceled.load(Ordering::Relaxed)
    }
}

fn transfer(request: Request, canceled: &AtomicBool) -> Response {
    let mut easy = Easy2::new(Receiver {
        canceled,
        body: Vec::new(),
        headers: BTreeMap::new(),
        header_bytes: 0,
    });
    let outcome = configure(&mut easy, request).and_then(|()| easy.perform());
    let status = easy.response_code().unwrap_or_default();
    let data = easy.get_mut();
    if let Err(error) = outcome {
        return Response::error(status, error.to_string());
    }
    let body = std::mem::take(&mut data.body);
    if status >= 400 {
        let mut message = format!("HTTP {status}").into_bytes();
        if !body.is_empty() {
            message.extend_from_slice(b": ");
            message.extend_from_slice(&body);
        }
        return Response::error(status, message);
    }
    Response {
        status,
        body: Some(body),
        headers: std::mem::take(&mut data.headers),
        error: None,
    }
}

fn configure(easy: &mut Easy2<Receiver<'_>>, request: Request) -> Result<(), curl::Error> {
    let Some((scheme, _)) = request.url.split_once("://") else {
        return Err(curl::Error::new(1));
    };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return Err(curl::Error::new(1));
    }
    easy.url(&request.url)?;
    let protocols = std::ffi::c_long::from(curl_sys::CURLPROTO_HTTP | curl_sys::CURLPROTO_HTTPS);
    for option in [
        curl_sys::CURLOPT_PROTOCOLS,
        curl_sys::CURLOPT_REDIR_PROTOCOLS,
    ] {
        let result = unsafe { curl_sys::curl_easy_setopt(easy.raw(), option, protocols) };
        if result != curl_sys::CURLE_OK {
            return Err(curl::Error::new(result));
        }
    }
    easy.proxy("")?;
    easy.progress(true)?;
    easy.connect_timeout(Duration::from_secs(5))?;
    easy.low_speed_limit(1)?;
    easy.low_speed_time(Duration::from_secs(5))?;
    easy.timeout(Duration::from_secs(30))?;
    easy.follow_location(request.follow_location)?;
    easy.max_redirections(10)?;
    let method = request.method.to_ascii_uppercase();
    if method == "HEAD" {
        easy.nobody(true)?;
    } else if method != "GET" && (method == "POST" || !request.data.is_empty()) {
        easy.post_fields_copy(c_string(&request.data))?;
    }
    if method != "GET" && method != "POST" && method != "HEAD" {
        easy.custom_request(&request.method)?;
    }
    let mut headers = List::new();
    for (name, value) in request.headers {
        if name.contains(['\r', '\n']) || value.contains(['\r', '\n']) {
            return Err(curl::Error::new(43));
        }
        headers.append(&format!("{name}: {value}"))?;
    }
    easy.http_headers(headers)
}

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    resource: &str,
    requests: &Rc<Requests>,
    sender: &mpsc::UnboundedSender<Completed>,
) -> mlua::Result<[(i64, Function); 2]> {
    let owner = resource.to_owned();
    let queue = requests.clone();
    let replies = sender.clone();
    let submit = lua.create_function(move |lua, table: Table| {
        let request = Request::decode(table)?;
        Ok(queue.submit(lua, &owner, request, &replies))
    })?;
    globals.raw_set("PerformHttpRequestInternalEx", submit.clone())?;
    let owner = resource.to_owned();
    let queue = requests.clone();
    let replies = sender.clone();
    let json = lua.create_function(move |lua, (data, length): (LuaString, usize)| {
        let bytes = data.as_bytes();
        let bytes = bytes
            .get(..length)
            .ok_or_else(|| Error::runtime("invalid HTTP request data length"))?;
        if std::str::from_utf8(bytes).is_err() {
            return Ok(-1);
        }
        let request = serde_json::from_slice::<JsonRequest>(bytes).map_err(Error::external)?;
        Ok(queue.submit(lua, &owner, request.into(), &replies))
    })?;
    globals.raw_set("PerformHttpRequestInternal", json.clone())?;
    let object = lua.create_function(move |lua, (data, length): (LuaString, usize)| {
        let bytes = data.as_bytes();
        let bytes = bytes
            .get(..length)
            .ok_or_else(|| Error::runtime("invalid HTTP request data length"))?;
        let Value::Table(table) = messagepack::unpack(lua, bytes)? else {
            return Err(Error::runtime("invalid msgpack type"));
        };
        submit.call::<i32>(table)
    })?;
    lua.load(include_str!("outbound_http.lua"))
        .set_name("Outbound HTTP")
        .exec()?;
    Ok([(JSON_HASH, json), (OBJECT_HASH, object)])
}
