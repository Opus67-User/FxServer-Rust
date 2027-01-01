use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use curl::easy::{Easy2, Handler, HttpVersion, List, WriteError};
use mlua::{Error, Function, Lua, LuaString, Table, Value, WeakLua};
use serde::Deserialize;
use tokio::{
    sync::{Semaphore, mpsc},
    task::AbortHandle,
};

use super::{arguments::c_string, events::Events};
use crate::scripting::messagepack;

pub(super) const JSON_HASH: i64 = 0x8e8c_c653;
pub(super) const OBJECT_HASH: i64 = 0x6b17_1e87;
const EVENT: &[u8] = b"__cfx_internal:httpResponse";
const MAX_REQUESTS: usize = 1024;
const MAX_TRANSFERS: usize = 100;
const MAX_IDLE: usize = 32;
const BYTE_LIMIT: usize = messagepack::MAX_BYTES - 1024 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const SILENCE_TIMEOUT: Duration = Duration::from_secs(300);

pub(in crate::scripting) struct Requests {
    primary_port: Option<u16>,
    transfers: Arc<Semaphore>,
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
    fn decode(value: &Table) -> Option<Self> {
        let text = |value: Value| match value {
            Value::String(text) => Some(text.as_bytes().to_vec()),
            _ => None,
        };
        let field = |name: &str| value.raw_get::<Value>(name).ok();
        let string = |name: &str, missing: &str| match field(name)? {
            Value::Nil => Some(missing.as_bytes().to_vec()),
            value => text(value),
        };
        let utf8 = |bytes: Vec<u8>| String::from_utf8(bytes).ok();
        let headers = match field("headers")? {
            Value::Table(fields) if fields.raw_len() == 0 => fields
                .pairs::<Value, Value>()
                .map(|pair| {
                    let (name, value) = pair.ok()?;
                    Some((utf8(text(name)?)?, utf8(text(value)?)?))
                })
                .collect::<Option<BTreeMap<_, _>>>()?,
            _ => BTreeMap::new(),
        };
        let follow_location = match field("followLocation")? {
            Value::Nil => false,
            Value::Boolean(follow) => follow,
            _ => return None,
        };
        Some(Self {
            url: utf8(string("url", "")?)?,
            method: utf8(string("method", "GET")?)?,
            data: string("data", "")?,
            headers,
            follow_location,
        })
    }
}

fn origin(url: &str) -> Option<&str> {
    let authority = url.find("://")? + 3;
    let end = url[authority..]
        .find(['/', '?', '#'])
        .map_or(url.len(), |length| authority + length);
    (!url[authority..end].contains('@')).then_some(&url[..end])
}

fn relay_url(url: &str, port: u16) -> Option<String> {
    let (scheme, destination) = url.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("https") && !scheme.eq_ignore_ascii_case("http") {
        return None;
    }
    let (authority, path) =
        destination.split_at(destination.find('/').unwrap_or(destination.len()));
    if authority.contains(['@', '?', '#']) {
        return None;
    }
    let host = authority
        .split_once(':')
        .map_or(authority, |(host, _)| host);
    let prefix = host.strip_suffix(".users.cfx.re")?;
    (!prefix.is_empty()).then(|| format!("http://localhost:{port}{path}"))
}

impl Requests {
    pub(in crate::scripting) fn new(primary_port: Option<u16>) -> Self {
        Self {
            primary_port,
            transfers: Arc::new(Semaphore::new(MAX_TRANSFERS)),
            sequence: Cell::default(),
            active: RefCell::default(),
        }
    }

    fn submit(
        &self,
        lua: &Lua,
        owner: &str,
        mut request: Request,
        client: Arc<Client>,
        sender: &mpsc::UnboundedSender<Completed>,
    ) -> i32 {
        if self.active.borrow().len() >= MAX_REQUESTS || request.data.len() > BYTE_LIMIT {
            return -1;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return -1;
        };
        if let Some(port) = self.primary_port
            && let Some(local) = relay_url(&request.url, port)
        {
            request.url = local;
        }
        let token = self.sequence.get();
        let Some(next) = token.checked_add(1) else {
            return -1;
        };
        self.sequence.set(next);
        let canceled = Arc::new(AtomicBool::new(false));
        let flag = canceled.clone();
        let sender = sender.clone();
        let transfers = Arc::clone(&self.transfers);
        let task = runtime
            .spawn(async move {
                let Ok(permit) = transfers.acquire_owned().await else {
                    return;
                };
                tokio::task::spawn_blocking(move || {
                    let _permit = permit;
                    let response = client.transfer(request, Arc::clone(&flag));
                    if !flag.load(Ordering::Relaxed) {
                        let _ = sender.send(Completed { token, response });
                    }
                });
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
            let deliver = |response: Response| {
                let values = response.values(&lua, reply.token)?;
                events.trigger_owned(EVENT, &pending.owner, values)
            };
            if deliver(reply.response).is_err() {
                deliver(Response::error(0, "Failure handling HTTP response"))?;
            }
        }
        Ok(())
    }

    pub(in crate::scripting) fn remove_resource(&self, resource: &str) {
        self.active
            .borrow_mut()
            .retain(|_, pending| pending.owner != resource);
    }
}

#[derive(Default)]
struct Client {
    idle: Mutex<Vec<(String, Easy2<Receiver>)>>,
}

#[derive(Default)]
struct Receiver {
    canceled: Arc<AtomicBool>,
    body: Vec<u8>,
    headers: BTreeMap<Vec<u8>, Vec<Vec<u8>>>,
    header_bytes: usize,
}

impl Handler for Receiver {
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
            if !value.is_empty() {
                self.headers.entry(name).or_default().push(value);
            }
        }
        true
    }

    fn progress(&mut self, _: f64, _: f64, _: f64, _: f64) -> bool {
        !self.canceled.load(Ordering::Relaxed)
    }
}

impl Client {
    fn take(&self, origin: &str) -> Option<Easy2<Receiver>> {
        let mut idle = self.idle.lock().unwrap();
        let index = idle.iter().rposition(|(name, _)| name == origin)?;
        Some(idle.remove(index).1)
    }

    fn keep(&self, origin: String, easy: Easy2<Receiver>) {
        let mut idle = self.idle.lock().unwrap();
        if idle.len() == MAX_IDLE {
            idle.remove(0);
        }
        idle.push((origin, easy));
    }

    fn transfer(&self, request: Request, canceled: Arc<AtomicBool>) -> Response {
        let origin = origin(&request.url).map(str::to_ascii_lowercase);
        let mut easy = origin
            .as_deref()
            .and_then(|origin| self.take(origin))
            .unwrap_or_else(|| Easy2::new(Receiver::default()));
        easy.get_mut().canceled = canceled;
        let url = request.url.clone();
        let outcome = configure(&mut easy, request).and_then(|()| easy.perform());
        let status = easy.response_code().unwrap_or_default();
        if let Err(error) = outcome {
            return Response::error(0, failure_text(&error, &url));
        }
        let data = std::mem::take(easy.get_mut());
        if let Some(origin) = origin
            && !data.canceled.load(Ordering::Relaxed)
            && matches!(easy.redirect_count(), Ok(0))
            && easy.http_headers(List::new()).is_ok()
        {
            easy.reset();
            self.keep(origin, easy);
        }
        let body = data.body;
        if status >= 400 {
            let mut message = format!("HTTP {status}: ").into_bytes();
            message.extend_from_slice(&body);
            return Response::error(status, message);
        }
        Response {
            status,
            body: Some(body),
            headers: data.headers,
            error: None,
        }
    }
}

fn failure_text(error: &curl::Error, url: &str) -> String {
    let description = match error.code() {
        1 => "Unsupported protocol",
        3 => "URL using bad/illegal format or missing URL",
        6 => "Couldn't resolve host name",
        7 => "Couldn't connect to server",
        _ => error.description(),
    };
    let detail = error.extra_description().unwrap_or(description);
    let detail = match error.code() {
        1 => {
            let scheme = url.split_once("://").map_or("", |(scheme, _)| scheme);
            format!("Protocol \"{scheme}\" not supported or disabled in libcurl")
        }
        3 => String::new(),
        7 => refused(detail).unwrap_or_else(|| detail.to_owned()),
        _ => detail.to_owned(),
    };
    format!(
        "{detail} - CURL error code {} ({description})",
        error.code()
    )
}

fn refused(detail: &str) -> Option<String> {
    let (target, rest) = detail
        .strip_prefix("Failed to connect to ")?
        .split_once(" after ")?;
    let (host, port) = target.rsplit_once(':')?;
    let (time, _) = rest.split_once(" ms: ")?;
    Some(format!(
        "Failed to connect to {host} port {port} after {time} ms: Connection refused"
    ))
}

fn configure(easy: &mut Easy2<Receiver>, request: Request) -> Result<(), curl::Error> {
    if let Some((scheme, _)) = request.url.split_once("://")
        && !scheme.eq_ignore_ascii_case("http")
        && !scheme.eq_ignore_ascii_case("https")
    {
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
    easy.useragent("FXServer/PerformHttpRequest")?;
    easy.max_connects(1)?;
    easy.progress(true)?;
    easy.http_version(HttpVersion::V2TLS)?;
    easy.connect_timeout(CONNECT_TIMEOUT)?;
    easy.low_speed_limit(1)?;
    easy.low_speed_time(SILENCE_TIMEOUT)?;
    easy.follow_location(request.follow_location)?;
    easy.max_redirections(10)?;
    if request.method.eq_ignore_ascii_case("HEAD") {
        easy.nobody(true)?;
    } else {
        let data = c_string(&request.data);
        if !data.is_empty() {
            easy.post_fields_copy(data)?;
        }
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
    let client = Arc::new(Client::default());
    let table_client = Arc::clone(&client);
    let queue = requests.clone();
    let replies = sender.clone();
    let submit = lua.create_function(move |lua, table: Table| {
        let request = Request::decode(&table)
            .ok_or_else(|| Error::runtime("native 000000006b171e87: bad cast"))?;
        Ok(queue.submit(lua, &owner, request, Arc::clone(&table_client), &replies))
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
        Ok(queue.submit(lua, &owner, request.into(), Arc::clone(&client), &replies))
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
    Ok([(JSON_HASH, json), (OBJECT_HASH, object)])
}

#[cfg(test)]
mod completion_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
    };

    #[test]
    fn relay_uses_the_bound_port_and_preserves_the_request_target() {
        for (url, target) in [
            (
                "https://probe.users.cfx.re:443/test?x=a%2Fb",
                "/test?x=a%2Fb",
            ),
            ("http://nested.probe.users.cfx.re", ""),
            ("HTTPS://probe.users.cfx.re/", "/"),
        ] {
            assert_eq!(
                relay_url(url, 31415),
                Some(format!("http://localhost:31415{target}"))
            );
        }
        for url in [
            "https://users.cfx.re/",
            "https://.users.cfx.re/",
            "https://probe.users.cfx.re.example/",
            "https://probe.USERS.CFX.RE/",
            "https://probe.users.cfx.re?test",
            "https://example.org/probe.users.cfx.re",
            "https://name@probe.users.cfx.re/",
            "file://probe.users.cfx.re/",
            "probe.users.cfx.re",
        ] {
            assert_eq!(relay_url(url, 31415), None, "{url}");
        }
    }

    #[test]
    fn reuse_is_per_resource_and_resets_the_request_and_response() -> anyhow::Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}/test", listener.local_addr()?);
        let server = std::thread::spawn(move || -> std::io::Result<()> {
            for count in [3, 1] {
                let (stream, _) = listener.accept()?;
                stream.set_read_timeout(Some(Duration::from_secs(3)))?;
                let mut input = BufReader::new(stream);
                for index in 0..count {
                    let mut head = String::new();
                    while !head.ends_with("\r\n\r\n") {
                        assert_ne!(input.read_line(&mut head)?, 0);
                    }
                    let extra = if count == 3 && index == 0 {
                        assert!(head.starts_with("POST ") && head.contains("X-Once: yes"));
                        let mut body = [0; 4];
                        input.read_exact(&mut body)?;
                        assert_eq!(&body, b"data");
                        "X-Once: yes\r\n"
                    } else {
                        assert!(head.starts_with("GET ") && !head.contains("X-Once"));
                        ""
                    };
                    write!(
                        input.get_mut(),
                        "HTTP/1.1 200 OK\r\n{extra}Content-Length: 2\r\n\r\nok"
                    )?;
                }
            }
            Ok(())
        });
        let client = Client::default();
        let other = Client::default();
        for (index, owner) in [&client, &client, &client, &other].into_iter().enumerate() {
            let mut request = Request::from(JsonRequest::default());
            request.url = url.clone();
            if index == 0 {
                request.method = "POST".into();
                request.data = b"data".to_vec();
                request.headers.insert("X-Once".into(), "yes".into());
            } else if index == 2 {
                request
                    .headers
                    .insert("Authorization".into(), "test".into());
            }
            let flag = Arc::new(AtomicBool::new(false));
            let response = owner.transfer(request, Arc::clone(&flag));
            flag.store(true, Ordering::Relaxed);
            assert_eq!(response.status, 200);
            assert_eq!(response.body.unwrap(), b"ok");
            assert_eq!(response.headers.contains_key(&b"X-Once"[..]), index == 0);
        }
        server.join().unwrap()?;
        Ok(())
    }

    #[test]
    fn requests_keep_method_and_body_like_stock() -> anyhow::Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}/start", listener.local_addr()?);
        let server = std::thread::spawn(move || -> std::io::Result<Vec<String>> {
            let mut seen = Vec::new();
            for reply in ["200 OK", "200 OK", "200 OK", "302 Found", "200 OK"] {
                let (stream, _) = listener.accept()?;
                stream.set_read_timeout(Some(Duration::from_secs(3)))?;
                let mut input = BufReader::new(stream);
                let mut head = String::new();
                while !head.ends_with("\r\n\r\n") {
                    input.read_line(&mut head)?;
                }
                let length = head
                    .lines()
                    .find_map(|line| line.strip_prefix("Content-Length: "))
                    .map_or(0, |length| length.parse().unwrap());
                let mut body = vec![0; length];
                std::io::Read::read_exact(&mut input, &mut body)?;
                seen.push(format!(
                    "{} {}",
                    head.lines().next().unwrap(),
                    String::from_utf8_lossy(&body)
                ));
                input.get_mut().write_all(
                    format!("HTTP/1.1 {reply}\r\nLocation: /next\r\nConnection: close\r\nContent-Length: 0\r\n\r\n")
                        .as_bytes(),
                )?;
            }
            Ok(seen)
        });
        let client = Client::default();
        for (method, data) in [("GET", "body"), ("post", "x"), ("POST", ""), ("POST", "x")] {
            let mut request = Request::from(JsonRequest::default());
            request.url = url.clone();
            request.method = method.into();
            request.data = data.into();
            let response = client.transfer(request, Arc::new(AtomicBool::new(false)));
            assert_eq!(response.status, 200);
        }
        assert_eq!(
            server.join().unwrap()?,
            [
                "GET /start HTTP/1.1 body",
                "post /start HTTP/1.1 x",
                "POST /start HTTP/1.1 ",
                "POST /start HTTP/1.1 x",
                "POST /next HTTP/1.1 ",
            ]
        );
        Ok(())
    }

    #[test]
    fn user_agent_override_is_request_scoped_and_empty_404_returns_lua_string() -> anyhow::Result<()>
    {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}/missing", listener.local_addr()?);
        let server = std::thread::spawn(move || -> std::io::Result<()> {
            let (stream, _) = listener.accept()?;
            stream.set_read_timeout(Some(Duration::from_secs(3)))?;
            let mut input = BufReader::new(stream);
            for expected in [
                "FXServer/PerformHttpRequest",
                "Probe/14",
                "FXServer/PerformHttpRequest",
            ] {
                let mut head = String::new();
                while !head.ends_with("\r\n\r\n") {
                    assert_ne!(input.read_line(&mut head)?, 0);
                }
                let agents: Vec<_> = head
                    .lines()
                    .filter_map(|line| line.split_once(':'))
                    .filter(|(name, _)| name.eq_ignore_ascii_case("User-Agent"))
                    .map(|(_, value)| value.trim())
                    .collect();
                assert_eq!(agents, [expected]);
                input
                    .get_mut()
                    .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")?;
            }
            Ok(())
        });
        let client = Client::default();
        let lua = Lua::new();
        for token in 1..=3 {
            let mut request = Request::from(JsonRequest::default());
            request.url = url.clone();
            if token == 2 {
                request
                    .headers
                    .insert("user-agent".into(), "Probe/14".into());
            }
            let response = client.transfer(request, Arc::new(AtomicBool::new(false)));
            let [
                _,
                Value::Integer(404),
                Value::Nil,
                Value::Table(_),
                Value::String(error),
            ] = response.values(&lua, token)?
            else {
                panic!("unexpected Lua values for empty HTTP 404");
            };
            assert_eq!(error.as_bytes().as_ref(), b"HTTP 404: ");
        }
        server.join().unwrap()?;
        Ok(())
    }

    #[test]
    fn receiver_enforces_limits_and_cancellation() {
        let mut receiver = Receiver::default();
        receiver.canceled.store(true, Ordering::Relaxed);
        assert!(!receiver.progress(0.0, 0.0, 0.0, 0.0));
        receiver.header_bytes = 128 * 1024;
        assert!(!receiver.header(b"x"));
        receiver.body.resize(BYTE_LIMIT, 0);
        assert_eq!(receiver.write(b"x").unwrap(), 0);
    }
}
