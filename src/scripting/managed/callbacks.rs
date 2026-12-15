use std::{
    collections::HashMap,
    io::Read,
    rc::Rc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use mlua::{Function, Lua, MultiValue, Table, Value};

use super::super::StartedResource;

#[derive(Default)]
pub(super) struct Pending {
    next: u64,
    replies: HashMap<u64, (Instant, Table)>,
}

pub(super) enum Operation {
    Execute(String),
    Http(bool),
    Respond(String),
    Client(String),
}

impl Operation {
    pub(super) fn parse(query: &str) -> Result<Option<Self>> {
        let (kind, data) = query.split_once(' ').context("invalid managed operation")?;
        let decode = || -> Result<String> { Ok(String::from_utf8(STANDARD.decode(data)?)?) };
        Ok(match kind {
            "execute" => Some(Self::Execute(decode()?)),
            "http" => Some(Self::Http(decode()? == "1")),
            "respond" => Some(Self::Respond(decode()?)),
            "client" => Some(Self::Client(decode()?)),
            _ => None,
        })
    }
}

impl Pending {
    pub(super) fn apply(
        &mut self,
        resource: &Rc<StartedResource>,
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
                    lua.create_function(move |_, (request, response): (Table, Table)| {
                        let Some(resource) = weak.upgrade() else {
                            return Ok(());
                        };
                        let mut managed = resource
                            .managed
                            .try_borrow_mut()
                            .map_err(mlua::Error::external)?;
                        let host = managed
                            .as_mut()
                            .ok_or_else(|| mlua::Error::runtime("managed host stopped"))?;
                        let id = host.pending_http.next;
                        host.pending_http.next += 1;
                        let mut frame = format!("!{id}");
                        for field in ["method", "path", "address"] {
                            frame.push(':');
                            frame.push_str(
                                &STANDARD
                                    .encode(request.raw_get::<mlua::LuaString>(field)?.as_bytes()),
                            );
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
                        let now = Instant::now();
                        host.pending_http
                            .replies
                            .retain(|_, (expiry, _)| *expiry > now);
                        if host.pending_http.replies.len() >= 64 || !host.enqueue(&frame) {
                            response.raw_get::<Function>("writeHead")?.call::<()>(503)?;
                            return response.raw_get::<Function>("send")?.call::<()>(());
                        }
                        host.pending_http
                            .replies
                            .insert(id, (now + Duration::from_secs(30), response));
                        Ok(())
                    })?;
                set.call::<()>(callback)?;
            }
            Operation::Respond(data) => {
                let mut fields = data.split(':');
                let id = fields.next().context("missing HTTP id")?.parse::<u64>()?;
                let Some((_, reply)) = self.replies.remove(&id) else {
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
            Operation::Client(data) => client_event(lua, &data)?,
        }
        Ok(())
    }
}

fn string(lua: &Lua, input: &mut &[u8]) -> Result<mlua::LuaString> {
    let mut length = 0;
    for shift in (0..=21).step_by(7) {
        let byte = read::<1>(input)?[0];
        length |= usize::from(byte & 127) << shift;
        if byte < 128 {
            let text = input
                .split_off(..length)
                .context("truncated event string")?;
            return Ok(lua.create_string(text)?);
        }
    }
    anyhow::bail!("invalid string length")
}

fn read<const N: usize>(input: &mut &[u8]) -> Result<[u8; N]> {
    let mut bytes = [0; N];
    input.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn client_event(lua: &Lua, data: &str) -> Result<()> {
    let mut fields = data.split(':');
    let target = fields.next().context("missing player")?.parse::<i32>()?;
    let speed = fields.next().context("missing event speed")?;
    let frame = STANDARD.decode(fields.next().context("missing client event")?)?;
    let mut input = frame.as_slice();
    let name = string(lua, &mut input)?;
    let count = read::<1>(&mut input)?[0];
    let mut args = MultiValue::new();
    for _ in 0..count {
        args.push_back(match read::<1>(&mut input)?[0] {
            0 => Value::Nil,
            1 => Value::String(string(lua, &mut input)?),
            2 => Value::Integer(i32::from_le_bytes(read(&mut input)?).into()),
            3 => Value::Boolean(read::<1>(&mut input)?[0] != 0),
            4 => Value::Number(f64::from_le_bytes(read(&mut input)?)),
            5 => Value::Number(f32::from_le_bytes(read(&mut input)?).into()),
            6 => Value::Integer(i64::from_le_bytes(read(&mut input)?)),
            _ => anyhow::bail!("invalid client event argument"),
        });
    }
    ensure!(input.is_empty(), "trailing client event data");
    if speed.is_empty() {
        lua.globals()
            .raw_get::<Function>("TriggerClientEvent")?
            .call::<()>((name, target, args))?;
    } else {
        lua.globals()
            .raw_get::<Function>("TriggerLatentClientEvent")?
            .call::<()>((name, target, speed.parse::<i32>()?, args))?;
    }
    Ok(())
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
        let key = lua.create_string(&data)?;
        let response = match kind {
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
                    .call::<i32>(key)?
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
                .call::<Option<mlua::LuaString>>(key)?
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
                function("DeleteResourceKvp")?.call::<()>(key)?;
                None
            }
            _ => anyhow::bail!("unknown managed KVP request"),
        };
        self.reply.send(response)?;
        Ok(())
    }
}
