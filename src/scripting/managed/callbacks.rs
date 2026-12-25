use std::{
    collections::HashMap,
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use mlua::{Function, Lua, Table, Value};

use super::super::StartedResource;

#[derive(Default)]
pub(super) struct Pending {
    next: u64,
    replies: HashMap<u64, Reply>,
    cancelled: Vec<u64>,
}

struct Reply {
    expires: Instant,
    request: Table,
    response: Table,
}

pub(super) enum Operation {
    Execute(String),
    Http(bool),
    HttpData(u64),
    Respond(String),
    Client(String),
    Subscribe(String),
}

impl Operation {
    pub(super) fn parse(query: &str) -> Result<Option<Self>> {
        let (kind, data) = query.split_once(' ').context("invalid managed operation")?;
        let decode = || -> Result<String> { Ok(String::from_utf8(STANDARD.decode(data)?)?) };
        Ok(match kind {
            "execute" => Some(Self::Execute(decode()?)),
            "http" => Some(Self::Http(decode()? == "1")),
            "http_data" => Some(Self::HttpData(decode()?.parse()?)),
            "respond" => Some(Self::Respond(decode()?)),
            "subscribe" => Some(Self::Subscribe(decode()?)),
            "client" => Some(Self::Client(decode()?)),
            _ => None,
        })
    }
}

fn with_host(
    weak: &Weak<StartedResource>,
    handle: impl FnOnce(&mut super::Host) -> mlua::Result<()>,
) -> mlua::Result<()> {
    if let Some(resource) = weak.upgrade()
        && let Some(host) = resource
            .managed
            .try_borrow_mut()
            .map_err(mlua::Error::external)?
            .as_mut()
    {
        handle(host)?;
    }
    Ok(())
}

fn reject(response: &Table, status: u16) -> mlua::Result<()> {
    response
        .raw_get::<Function>("writeHead")?
        .call::<()>(status)?;
    response.raw_get::<Function>("send")?.call::<()>(())
}

impl super::Host {
    fn open_request(
        &mut self,
        lua: &Lua,
        owner: &Weak<StartedResource>,
        request: Table,
        response: Table,
    ) -> mlua::Result<()> {
        let now = Instant::now();
        self.pending_http
            .replies
            .retain(|_, reply| reply.expires > now);
        if self.pending_http.replies.len() >= 64 {
            return reject(&response, 503);
        }
        let id = self.pending_http.next;
        self.pending_http.next += 1;
        let mut frame = format!("!{id}");
        for field in ["method", "path", "address"] {
            frame.push(':');
            frame.push_str(&STANDARD.encode(request.raw_get::<mlua::LuaString>(field)?.as_bytes()));
        }
        for pair in request
            .raw_get::<Table>("headers")?
            .pairs::<mlua::LuaString, mlua::LuaString>()
        {
            let (name, value) = pair?;
            frame.push(':');
            frame.push_str(&STANDARD.encode(name.as_bytes()));
            frame.push(':');
            frame.push_str(&STANDARD.encode(value.as_bytes()));
        }
        let weak = owner.clone();
        let cancel = lua.create_function(move |_, ()| {
            with_host(&weak, |host| {
                host.cancel_request(id);
                Ok(())
            })
        })?;
        request
            .raw_get::<Function>("setCancelHandler")?
            .call::<()>(cancel)?;
        if !self.enqueue(&frame) {
            return reject(&response, 503);
        }
        self.pending_http.replies.insert(
            id,
            Reply {
                expires: now + Duration::from_secs(30),
                request,
                response,
            },
        );
        Ok(())
    }

    fn cancel_request(&mut self, id: u64) -> Option<Reply> {
        if !self.enqueue(&format!("!-{id}")) {
            self.pending_http.cancelled.push(id);
        }
        self.pending_http.replies.remove(&id)
    }

    pub(super) fn retry_cancellations(&mut self) {
        for id in std::mem::take(&mut self.pending_http.cancelled) {
            self.cancel_request(id);
        }
    }

    fn request_body(&mut self, id: u64, body: mlua::LuaString) -> mlua::Result<()> {
        if !self.pending_http.replies.contains_key(&id) {
            return Ok(());
        }
        const MAX_BODY: usize = (super::MAX_BATCH - 24) / 4 * 3;
        let status = if body.as_bytes().len() > MAX_BODY {
            413
        } else if !self.enqueue(&format!("!+{id}:{}", STANDARD.encode(body.as_bytes()))) {
            503
        } else {
            return Ok(());
        };
        if let Some(reply) = self.cancel_request(id) {
            reject(&reply.response, status)?;
        }
        Ok(())
    }
}

impl Pending {
    pub(super) fn apply(
        &mut self,
        resource: &Rc<StartedResource>,
        routes: &super::Routes,
        op: Operation,
        commands: &mut Vec<String>,
    ) -> Result<()> {
        let lua = resource
            .lua
            .as_ref()
            .context("missing managed callback VM")?;
        match op {
            Operation::Execute(line) => commands.push(line),
            Operation::Http(enabled) => {
                let set: Function = lua.globals().raw_get("SetHttpHandler")?;
                if !enabled {
                    set.call::<()>(Value::Nil)?;
                    return Ok(());
                }
                let weak = Rc::downgrade(resource);
                let callback =
                    lua.create_function(move |lua, (request, response): (Table, Table)| {
                        with_host(&weak, |host| {
                            host.open_request(lua, &weak, request, response)
                        })
                    })?;
                set.call::<()>(callback)?;
            }
            Operation::HttpData(id) => {
                let Some(reply) = self.replies.get(&id) else {
                    return Ok(());
                };
                let weak = Rc::downgrade(resource);
                let data = lua.create_function(move |_, body: mlua::LuaString| {
                    with_host(&weak, |host| host.request_body(id, body))
                })?;
                reply
                    .request
                    .raw_get::<Function>("setDataHandler")?
                    .call::<()>(data)?;
            }
            Operation::Respond(data) => {
                let mut fields = data.split(':');
                let id = fields.next().context("missing HTTP id")?.parse::<u64>()?;
                let Some(Reply {
                    response: reply, ..
                }) = self.replies.remove(&id)
                else {
                    return Ok(());
                };
                let body = STANDARD.decode(fields.next().context("missing HTTP body")?)?;
                let status = fields
                    .next()
                    .context("missing HTTP status")?
                    .parse::<u16>()?;
                let headers = lua.create_table()?;
                while let Some(name) = fields.next() {
                    let key = lua.create_string(STANDARD.decode(name)?)?;
                    let value = lua.create_string(
                        STANDARD.decode(fields.next().context("missing HTTP header value")?)?,
                    )?;
                    headers.raw_set(key, value)?;
                }
                reply
                    .raw_get::<Function>("writeHead")?
                    .call::<()>((status, headers))?;
                reply
                    .raw_get::<Function>("send")?
                    .call::<()>(lua.create_string(body)?)?;
            }
            Operation::Client(data) => super::events::client_event(lua, &data)?,
            Operation::Subscribe(name) => routes.subscribe(resource, name)?,
        }
        Ok(())
    }
}

fn native(lua: &Lua, data: &str) -> Result<Option<Vec<u8>>> {
    let (name, args) = data
        .split_once('\0')
        .context("missing managed native arguments")?;
    let function = || lua.globals().raw_get::<Function>(name);
    let args = args.split('\0').collect::<Vec<_>>();
    let value = match (name, args.as_slice()) {
        ("IsPrincipalAceAllowed" | "IsPlayerAceAllowed", [principal, object]) => {
            let allowed = function()?.call::<Value>((*principal, *object))?;
            return Ok(matches!(allowed, Value::Integer(1) | Value::Boolean(true)).then(Vec::new));
        }
        ("GetNumResourceMetadata", [resource, key]) => {
            function()?.call::<Value>((*resource, *key))?
        }
        ("GetResourceMetadata", [resource, key, index]) => {
            function()?.call::<Value>((*resource, *key, index.parse::<i32>()?))?
        }
        (
            "GetPlayerPing"
            | "GetPlayerRoutingBucket"
            | "GetPlayerPed"
            | "GetPlayerEndpoint"
            | "GetNumPlayerIdentifiers",
            [player],
        ) => function()?.call::<Value>(*player)?,
        ("GetPlayerIdentifier" | "SetPlayerRoutingBucket", [player, index]) => {
            function()?.call::<Value>((*player, index.parse::<i32>()?))?
        }
        ("SetRoutingBucketPopulationEnabled", [bucket, enabled]) => {
            function()?.call::<Value>((bucket.parse::<i32>()?, *enabled == "1"))?
        }
        _ => anyhow::bail!("unsupported managed native request"),
    };
    Ok(match value {
        Value::Nil => None,
        Value::String(value) => Some(value.as_bytes().to_vec()),
        Value::Integer(value) => Some(i32::try_from(value)?.to_le_bytes().to_vec()),
        _ => anyhow::bail!("unexpected managed native result"),
    })
}

pub(super) struct ScriptCall {
    query: String,
    reply: std::sync::mpsc::SyncSender<Option<Vec<u8>>>,
}

impl ScriptCall {
    pub(super) fn request(
        sender: &std::sync::mpsc::SyncSender<Self>,
        query: &str,
    ) -> Result<Option<Vec<u8>>> {
        let (reply, result) = std::sync::mpsc::sync_channel(1);
        sender.try_send(Self {
            query: query.to_owned(),
            reply,
        })?;
        Ok(result.recv_timeout(Duration::from_secs(2))?)
    }

    pub(super) fn resolve(self, lua: &Lua) -> Result<()> {
        let (kind, encoded) = self
            .query
            .split_once(' ')
            .context("invalid managed script request")?;
        let data = STANDARD.decode(encoded)?;
        let function = |name: &str| lua.globals().raw_get::<Function>(name);
        let id = || -> Result<i32> { Ok(std::str::from_utf8(&data)?.parse()?) };
        let key = || lua.create_string(&data);
        let response = match kind {
            "native" => native(lua, std::str::from_utf8(&data)?)?,
            "save" => {
                let mut parts = data.splitn(3, |b| *b == 0);
                let length =
                    std::str::from_utf8(parts.next().unwrap_or_default())?.parse::<i32>()?;
                let path = lua.create_string(parts.next().context("missing file name")?)?;
                let body = lua.create_string(parts.next().context("missing file data")?)?;
                let owner = function("GetCurrentResourceName")?.call::<mlua::LuaString>(())?;
                let saved =
                    function("SaveResourceFile")?.call::<Value>((owner, path, body, length))?;
                matches!(saved, Value::Integer(1)).then(Vec::new)
            }
            "kvp_start" => Some(
                function("StartFindKvp")?
                    .call::<i32>(key()?)?
                    .to_le_bytes()
                    .to_vec(),
            ),
            "kvp_next" => function("FindKvp")?
                .call::<Option<mlua::LuaString>>(id()?)?
                .map(|s| s.as_bytes().to_vec()),
            "kvp_end" => {
                function("EndFindKvp")?.call::<()>(id()?)?;
                None
            }
            "kvp_get" => function("GetResourceKvpString")?
                .call::<Option<mlua::LuaString>>(key()?)?
                .map(|s| s.as_bytes().to_vec()),
            "kvp_set" => {
                let mut parts = data.splitn(2, |b| *b == 0);
                let name = lua.create_string(parts.next().unwrap_or_default())?;
                let value =
                    lua.create_string(parts.next().context("missing managed KVP value")?)?;
                function("SetResourceKvp")?.call::<()>((name, value))?;
                None
            }
            "kvp_delete" => {
                function("DeleteResourceKvp")?.call::<()>(key()?)?;
                None
            }
            _ => anyhow::bail!("unknown managed KVP request"),
        };
        self.reply.send(response)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::ServerConfig, resources::ResourceCatalog, scripting::ScriptRuntime};
    use std::{fs, sync::mpsc::sync_channel};

    fn resolve(lua: &Lua, query: &str) -> Result<Option<Vec<u8>>> {
        let (reply, result) = sync_channel(1);
        ScriptCall {
            query: query.to_owned(),
            reply,
        }
        .resolve(lua)?;
        Ok(result.try_recv()?)
    }

    #[test]
    fn managed_script_calls() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("probe");
        fs::create_dir(&root)?;
        fs::write(
            root.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\nserver_only 'yes'",
        )?;
        fs::write(root.join("probe.lua"), "")?;
        let mut config = ServerConfig::default();
        config.start_resources.push("probe".into());
        let catalog = ResourceCatalog::discover(directory.path())?;
        let runtime = ScriptRuntime::start(&catalog, &config)?;
        let resources = runtime.lifecycle.resources.borrow();
        let lua = resources[0].test_lua();
        let body = "a\0bé".repeat(8192);
        let save = format!(
            "save {}",
            STANDARD.encode(format!("{}\0probe.txt\0{body}!", body.len()))
        );
        let native = format!(
            "native {}",
            STANDARD.encode("GetResourceMetadata\0probe\0server_script\0\x30")
        );
        let rounds = if std::env::var_os("PROFILE_MANAGED_CALLS").is_some() {
            500
        } else {
            1
        };
        for (query, expected, count) in [
            (&save, Vec::new(), rounds),
            (&native, b"probe.lua".to_vec(), rounds * 20),
        ] {
            lua.gc_collect()?;
            let start = Instant::now();
            let mut peak = lua.used_memory();
            for _ in 0..count {
                assert_eq!(resolve(lua, query)?.as_ref(), Some(&expected));
                peak = peak.max(lua.used_memory());
            }
            eprintln!(
                "{count} calls {:?} peak sampled Lua bytes {peak}",
                start.elapsed()
            );
        }
        assert_eq!(fs::read(root.join("probe.txt"))?, body.as_bytes());
        Ok(())
    }
}
