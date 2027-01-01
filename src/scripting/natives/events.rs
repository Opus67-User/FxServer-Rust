mod connection;

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet, VecDeque},
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

use mlua::{Error, Lua, LuaString, MultiValue, Table, Value};
use tokio::sync::mpsc;

use crate::{
    config::{SharedStartupState, StartupState},
    server::{
        ClientEvent, ConnectionRequest, DecoyResult, DecoyShot, MAX_EVENT_NAME,
        MAX_SENT_EVENT_PAYLOAD, ServerEvent,
    },
};

use super::{
    arguments::{
        ScalarArgument, c_string, convert_string, scalar_argument, sized_buffer, string_argument,
    },
    players::{player_id, strict_integer},
    references::References,
};
use crate::scripting::{
    messagepack, performance, remote,
    script_host::{self, Host},
};

const TRIGGER: u32 = 0x9131_0870;
const TRIGGER_CLIENT: u32 = 0x2f7a_49e6;
const TRIGGER_LATENT_CLIENT: u32 = 0x70b3_5890;
const REGISTER: u32 = 0xd233_a168;
const VOID_RESULT_SENTINEL: i64 = 0x7fed_cafe;
const MAX_DISPATCH_DEPTH: usize = 32;
const LARGE_EVENT: usize = 1_000_000;
const LARGE_EVENT_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Clone)]
struct Route {
    resource: Rc<str>,
    target: Target,
    active: Rc<Cell<bool>>,
}

#[derive(Clone)]
enum Target {
    Script(Rc<Host>),
    Foreign(Weak<remote::Host>),
}

struct Receiver {
    subscriptions: RefCell<HashSet<Vec<u8>>>,
    raw_events: Table,
    raw_payload: RefCell<Option<LuaString>>,
    active: Rc<Cell<bool>>,
}

#[derive(Default)]
pub(in crate::scripting) struct Events {
    sessions: Option<crate::server::Sessions>,
    clients_disconnected: Cell<bool>,
    routes: RefCell<HashMap<Vec<u8>, Rc<Vec<Route>>>>,
    frames: RefCell<Vec<bool>>,
    last_canceled: Cell<bool>,
    connecting: RefCell<Vec<Rc<RefCell<connection::Connection>>>>,
    player_renames: RefCell<VecDeque<(u32, Vec<u8>)>>,
}

impl Events {
    pub(in crate::scripting) fn new(sessions: Option<crate::server::Sessions>) -> Self {
        Self {
            sessions,
            ..Self::default()
        }
    }

    pub(super) fn has_clients(&self) -> bool {
        !self.clients_disconnected.get()
            && self
                .sessions
                .as_ref()
                .is_none_or(crate::server::Sessions::has_connected)
    }

    pub(in crate::scripting) fn disconnect_clients(&self) {
        self.clients_disconnected.set(true);
    }

    fn register(&self, lua: &Lua, event: &[u8]) {
        let (Some(receiver), Some(host)) =
            (lua.app_data_ref::<Receiver>(), script_host::current(lua))
        else {
            return;
        };
        if !receiver.active.get() || !receiver.subscriptions.borrow_mut().insert(event.to_vec()) {
            return;
        }
        let mut routes = self.routes.borrow_mut();
        Rc::make_mut(routes.entry(event.to_vec()).or_default()).push(Route {
            resource: Rc::clone(&host.name),
            target: Target::Script(host),
            active: Rc::clone(&receiver.active),
        });
    }

    pub(in crate::scripting) fn register_host(
        &self,
        resource: &Rc<str>,
        event: &[u8],
        host: Weak<remote::Host>,
    ) {
        let mut routes = self.routes.borrow_mut();
        let routes = Rc::make_mut(routes.entry(event.to_vec()).or_default());
        let known = routes
            .iter()
            .any(|route| route.resource == *resource && matches!(route.target, Target::Foreign(_)));
        if !known {
            routes.push(Route {
                resource: Rc::clone(resource),
                target: Target::Foreign(host),
                active: Rc::new(Cell::new(true)),
            });
        }
    }

    pub(in crate::scripting) fn unregister(&self, resource: &str) {
        for connection in self.connecting.borrow().iter() {
            connection.borrow_mut().remove_card_callback(resource);
        }
        self.routes.borrow_mut().retain(|_, entries| {
            Rc::make_mut(entries).retain(|entry| {
                if entry.resource.as_ref() != resource {
                    return true;
                }
                entry.active.set(false);
                false
            });
            !entries.is_empty()
        });
    }

    fn cancel(&self) {
        if let Some(frame) = self.frames.borrow_mut().last_mut() {
            *frame = true;
        }
    }

    pub(in crate::scripting) fn trigger_resource(
        &self,
        event: &[u8],
        resource: &str,
    ) -> mlua::Result<bool> {
        let mut payload = Vec::new();
        rmp::encode::write_array_len(&mut payload, 1).map_err(Error::external)?;
        rmp::encode::write_str(&mut payload, resource).map_err(Error::external)?;
        self.trigger(event, &payload)
    }

    pub(in crate::scripting) fn trigger_empty(&self, event: &[u8]) -> mlua::Result<bool> {
        self.trigger(event, &[0x90])
    }

    pub(in crate::scripting) fn trigger_args(
        &self,
        event: &[u8],
        values: impl IntoIterator<Item = Value>,
    ) -> mlua::Result<bool> {
        self.trigger(event, &messagepack::pack(values.into_iter().collect())?)
    }

    pub(in crate::scripting) fn trigger_scope(
        &self,
        observer: u16,
        player: u16,
        entered: bool,
    ) -> mlua::Result<bool> {
        let data = std::collections::BTreeMap::from([
            ("for", observer.to_string()),
            ("player", player.to_string()),
        ]);
        let payload = rmp_serde::to_vec(&(data,)).map_err(Error::external)?;
        let name = if entered {
            b"playerEnteredScope".as_slice()
        } else {
            b"playerLeftScope"
        };
        self.trigger(name, &payload)
    }

    pub(in crate::scripting) fn trigger_decoy_result(
        &self,
        result: &DecoyResult,
    ) -> mlua::Result<bool> {
        let payload = rmp_serde::to_vec_named(&(result.player.to_string(), &result.report))
            .map_err(Error::external)?;
        self.trigger(b"playerDecoyResult", &payload)
    }

    pub(in crate::scripting) fn trigger_decoy_shot(
        &self,
        player: u16,
        shot: DecoyShot,
    ) -> mlua::Result<bool> {
        let payload =
            rmp_serde::to_vec_named(&(player.to_string(), shot)).map_err(Error::external)?;
        self.trigger(b"playerShotDecoy", &payload)
    }

    pub(in crate::scripting) fn trigger_network(&self, event: &ClientEvent) {
        if matches!(
            event.name.as_slice(),
            b"playerConnecting"
                | b"playerJoining"
                | b"playerDropped"
                | b"onPlayerNameChanged"
                | b"playerShotThroughWall"
                | b"playerDecoyResult"
                | b"playerShotDecoy"
        ) {
            return;
        }
        if let Err(error) = self.dispatch(&event.name, &event.payload, Some(event.source), None) {
            crate::console::error!("could not dispatch a client resource event: {error:#}");
        }
    }

    pub(in crate::scripting) fn trigger_connecting(
        &self,
        request: ConnectionRequest,
        references: &Rc<References>,
    ) {
        if request.notices.is_closed() {
            return;
        }
        let name = request.name.clone();
        let source = request.source;
        let connection = connection::Connection::new(request);
        let allowed = self
            .dispatch_with(b"playerConnecting", true, None, |route| {
                route.deliver_connecting(source, &name, &connection, references)
            })
            .unwrap_or(false);
        connection.borrow_mut().dispatched(allowed);
        if connection.borrow().active() {
            self.connecting.borrow_mut().push(connection);
        }
    }

    pub(in crate::scripting) fn submit_card(&self, source: u32, raw: &str) -> mlua::Result<()> {
        let callback = self.connecting.borrow().iter().find_map(|connection| {
            let connection = connection.borrow();
            (connection.source == source)
                .then(|| connection.submission_callback())
                .flatten()
        });
        let Some((callback, lua)) = callback.and_then(|callback| {
            let lua = callback.lua()?;
            Some((callback, lua))
        }) else {
            return Ok(());
        };
        let Ok(parsed) = serde_json::from_str::<serde_json::Value>(raw) else {
            return Ok(());
        };
        let payload = rmp_serde::to_vec(&(parsed,)).map_err(Error::external)?;
        let Value::Table(args) = messagepack::unpack(&lua, &payload)? else {
            return Ok(());
        };
        callback.notify(MultiValue::from_vec(vec![
            args.raw_get(1)?,
            Value::String(lua.create_string(raw)?),
        ]))
    }

    pub(in crate::scripting) fn reap_connections(&self) {
        self.connecting
            .borrow_mut()
            .retain(|connection| connection.borrow().active());
    }

    pub(in crate::scripting) fn trigger_joining(&self, source: u16, previous: u32) {
        match rmp_serde::to_vec(&(previous.to_string(),)) {
            Ok(payload) => self.trigger_player_event(b"playerJoining", &payload, source.into()),
            Err(error) => crate::console::error!("could not serialize playerJoining: {error:#}"),
        }
    }

    pub(super) fn queue_player_rename(&self, source: u32, old: &str, new: &str, resource: &str) {
        let payload = rmp_serde::to_vec(&(old, new, resource))
            .expect("player fields serialize to MessagePack");
        self.player_renames
            .borrow_mut()
            .push_back((source, payload));
    }

    pub(in crate::scripting) fn dispatch_player_renames(&self) -> bool {
        let renames = std::mem::take(&mut *self.player_renames.borrow_mut());
        let pending = !renames.is_empty();
        for (source, payload) in renames {
            self.trigger_player_event(b"onPlayerNameChanged", &payload, source);
        }
        pending
    }

    pub(in crate::scripting) fn trigger_player_drop(
        &self,
        source: u32,
        reason: &[u8],
        resource: &str,
        code: u32,
    ) {
        let mut payload = Vec::new();
        rmp::encode::write_array_len(&mut payload, 3).expect("Vec writes cannot fail");
        rmp::encode::write_str_len(&mut payload, reason.len() as u32)
            .expect("Vec writes cannot fail");
        payload.extend_from_slice(reason);
        rmp::encode::write_str(&mut payload, resource).expect("Vec writes cannot fail");
        rmp::encode::write_uint(&mut payload, code.into()).expect("Vec writes cannot fail");
        self.trigger_player_event(b"playerDropped", &payload, source);
    }

    fn trigger_player_event(&self, event: &[u8], payload: &[u8], source: u32) {
        if let Err(error) = self.dispatch_with(event, true, None, |route| {
            route.deliver_internal(event, payload, source)
        }) {
            crate::console::error!("could not dispatch a player event: {error:#}");
        }
    }

    pub(in crate::scripting) fn trigger_rcon_command(&self, name: &str, args: &[String]) -> bool {
        let payload =
            rmp_serde::to_vec(&(name, args)).expect("command text serializes to MessagePack");
        self.canceled(b"rconCommand", self.trigger(b"rconCommand", &payload))
    }

    pub(in crate::scripting) fn trigger_command_fallback(&self, line: &str, source: u16) -> bool {
        const EVENT: &[u8] = b"__cfx_internal:commandFallback";
        let payload = rmp_serde::to_vec(&(line,)).expect("command text serializes to MessagePack");
        let result = self.dispatch_with(EVENT, true, None, |route| {
            route.deliver_internal(EVENT, &payload, source.into())
        });
        self.canceled(EVENT, result)
    }

    fn canceled(&self, event: &[u8], result: mlua::Result<bool>) -> bool {
        result.map_or_else(
            |error| {
                let event = String::from_utf8_lossy(event);
                crate::console::error!("could not dispatch {event}: {error:#}");
                false
            },
            |allowed| !allowed,
        )
    }

    pub(in crate::scripting) fn trigger_game(&self, name: &[u8], arguments: &[u8]) -> bool {
        match self.trigger(name, arguments) {
            Ok(allowed) => allowed,
            Err(error) => {
                crate::console::error!("could not dispatch a game event: {error:#}");
                false
            }
        }
    }

    fn trigger(&self, event: &[u8], payload: &[u8]) -> mlua::Result<bool> {
        self.dispatch(event, payload, None, None)
    }

    pub(in crate::scripting) fn trigger_owned(
        &self,
        event: &[u8],
        resource: &str,
        values: impl IntoIterator<Item = Value>,
    ) -> mlua::Result<bool> {
        self.dispatch(
            event,
            &messagepack::pack(values.into_iter().collect())?,
            None,
            Some(resource),
        )
    }

    fn dispatch(
        &self,
        event: &[u8],
        payload: &[u8],
        source: Option<u16>,
        owner: Option<&str>,
    ) -> mlua::Result<bool> {
        if performance::collecting()
            && source.is_some()
            && let Some(routes) = self.routes.borrow().get(event)
        {
            let resources = routes.iter().map(|route| &route.resource);
            performance::received(event, payload.len(), resources);
        }
        self.dispatch_with(event, source.is_none(), owner, |route| {
            route.deliver(event, payload, source)
        })
    }

    fn dispatch_with(
        &self,
        event: &[u8],
        local: bool,
        owner: Option<&str>,
        deliver: impl Fn(&Route) -> mlua::Result<()>,
    ) -> mlua::Result<bool> {
        {
            let mut frames = self.frames.borrow_mut();
            if frames.len() >= MAX_DISPATCH_DEPTH {
                return Err(Error::runtime("local event nesting limit exceeded"));
            }
            frames.push(false);
        }
        if !event.starts_with(b"__cfx_nui:") {
            let deliveries = {
                let routes = self.routes.borrow();
                [local.then_some(b"*".as_slice()), Some(event)]
                    .map(|name| name.and_then(|name| routes.get(name).cloned()))
            };
            let _measured = (performance::collecting() && deliveries[1].is_some())
                .then(|| performance::event(event));
            for entry in deliveries
                .iter()
                .flatten()
                .flat_map(|entries| entries.iter().rev())
            {
                if owner.is_some_and(|owner| owner != entry.resource.as_ref()) {
                    continue;
                }
                if let Err(error) = deliver(entry) {
                    crate::console::error!(
                        "resource {:?} could not deliver an event: {error:#}",
                        entry.resource
                    );
                }
            }
        }
        let canceled = self.frames.borrow_mut().pop().expect("active local event");
        self.last_canceled.set(canceled);
        Ok(!canceled)
    }
}

impl Route {
    fn deliver(&self, event: &[u8], payload: &[u8], source: Option<u16>) -> mlua::Result<()> {
        match source {
            Some(id) => {
                let payload = messagepack::references::detach_references(payload);
                self.send(event, &payload, &format!("net:{id}"))
            }
            None => self.send(event, payload, ""),
        }
    }

    fn deliver_internal(&self, event: &[u8], payload: &[u8], source: u32) -> mlua::Result<()> {
        self.send(event, payload, &format!("internal-net:{source}"))
    }

    fn deliver_connecting(
        &self,
        source: u32,
        name: &str,
        connection: &Rc<RefCell<connection::Connection>>,
        references: &Rc<References>,
    ) -> mlua::Result<()> {
        let lua = match &self.target {
            Target::Script(host) => host.lua(),
            Target::Foreign(host) => host.upgrade().and_then(|host| host.lua(&self.resource)),
        };
        let Some(lua) = lua.filter(|_| self.active.get()) else {
            return Ok(());
        };
        let arguments = connection::arguments(&lua, &self.resource, name, connection, references)?;
        let arguments = arguments.sequence_values().collect::<mlua::Result<_>>()?;
        let payload = messagepack::pack_local(&lua, arguments)?;
        self.deliver_internal(b"playerConnecting", &payload, source)
    }

    fn send(&self, event: &[u8], payload: &[u8], source: &str) -> mlua::Result<()> {
        if !self.active.get() {
            return Ok(());
        }
        let host = match &self.target {
            Target::Script(host) => host,
            Target::Foreign(host) => {
                return host.upgrade().map_or(Ok(()), |host| {
                    host.event(&self.resource, event, payload, source)
                        .map_err(Error::external)
                });
            }
        };
        let Some(lua) = host.lua() else {
            return Ok(());
        };
        let startup = lua.app_data_ref::<crate::config::SharedStartupState>();
        let _span = startup.as_ref().and_then(|state| {
            if !crate::config::StartupState::read(state)
                .profiler
                .recording()
            {
                return None;
            }
            let event = String::from_utf8_lossy(event);
            crate::profiler::resource(state, &self.resource, &format!("event:{event}"))
        });
        let _watch = crate::watchdog::resource(&self.resource, || {
            format!("event:{}", String::from_utf8_lossy(event))
        });
        let raw = |lua: &Lua| -> mlua::Result<Option<LuaString>> {
            let receiver = lua.app_data_ref::<Receiver>().expect("event receiver");
            if receiver.raw_events.is_empty()
                || !receiver
                    .raw_events
                    .contains_key(lua.create_string(event)?)?
            {
                return Ok(None);
            }
            lua.create_string(payload).map(Some)
        };
        let raw = raw(&lua)?;
        let previous = replace_raw_payload(&lua, raw);
        let result = host.event(event, payload, source);
        replace_raw_payload(&lua, previous);
        result
    }
}

fn replace_raw_payload(lua: &Lua, payload: Option<LuaString>) -> Option<LuaString> {
    let receiver = lua.app_data_ref::<Receiver>().expect("event receiver");
    receiver.raw_payload.replace(payload)
}

fn warn_large_event(name: &[u8], size: usize) {
    thread_local! {
        static LAST: Cell<Option<Instant>> = const { Cell::new(None) };
    }
    let now = Instant::now();
    if LAST
        .get()
        .is_some_and(|last| now.duration_since(last) < LARGE_EVENT_INTERVAL)
    {
        return;
    }
    LAST.set(Some(now));
    crate::structured_trace::large_event_warning(name, size);
    crate::console::info!(
        "Warning: sending large event {} ({size} bytes). This may cause performance issues. Consider using latent events instead.",
        String::from_utf8_lossy(name)
    );
}

pub(super) fn trigger_result(allowed: bool) -> Value {
    if allowed {
        Value::Integer(VOID_RESULT_SENTINEL)
    } else {
        Value::Boolean(false)
    }
}

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    events: &Rc<Events>,
    server_events: Option<mpsc::Sender<ServerEvent>>,
    state: SharedStartupState,
) -> mlua::Result<()> {
    let bus = Rc::clone(events);
    globals.raw_set(
        "CancelEvent",
        lua.create_function(move |_, ()| {
            bus.cancel();
            Ok(false)
        })?,
    )?;

    let bus = Rc::clone(events);
    globals.raw_set(
        "WasEventCanceled",
        lua.create_function(move |_, ()| {
            Ok(if bus.last_canceled.get() {
                Value::Integer(1)
            } else {
                Value::Boolean(false)
            })
        })?,
    )?;

    let bus = Rc::clone(events);
    let stringify = string_argument(lua)?;
    let register_event = lua.create_function(move |lua, name: Value| {
        let name = convert_string(&stringify, name, REGISTER, 0)?;
        bus.register(lua, c_string(&name.as_bytes()));
        Ok(false)
    })?;
    globals.raw_set("RegisterResourceAsEventHandler", register_event)?;

    let bus = Rc::clone(events);
    let stringify = string_argument(lua)?;
    let length_slot = scalar_argument(lua, TRIGGER)?;
    globals.raw_set(
        "TriggerEventInternal",
        lua.create_function(move |_, (event, payload, length): (Value, Value, Value)| {
            let event = convert_string(&stringify, event, TRIGGER, 0)?;
            let payload = convert_string(&stringify, payload, TRIGGER, 1)?;
            let bytes = payload.as_bytes();
            let data = sized_buffer(&bytes, &length, &length_slot, TRIGGER, 1)?;
            if data.len() > messagepack::MAX_BYTES {
                return Err(Error::runtime("the event payload is too large"));
            }
            let event = event.as_bytes();
            bus.trigger(c_string(&event), data).map(trigger_result)
        })?,
    )?;

    let bus = Rc::clone(events);
    let transmit = server_events.clone();
    let stringify = string_argument(lua)?;
    let length_slot = scalar_argument(lua, TRIGGER_CLIENT)?;
    globals.raw_set(
        "TriggerClientEventInternal",
        lua.create_function(
            move |_, (event, target, payload, length): (Value, Value, Value, Value)| {
                let name = convert_string(&stringify, event, TRIGGER_CLIENT, 0)?;
                let target = convert_string(&stringify, target, TRIGGER_CLIENT, 1)?;
                let payload = convert_string(&stringify, payload, TRIGGER_CLIENT, 2)?;
                let name = name.as_bytes();
                let target = target.as_bytes();
                let payload = payload.as_bytes();
                let payload = sized_buffer(&payload, &length, &length_slot, TRIGGER_CLIENT, 2)?;
                send_client_event(
                    transmit.as_ref().filter(|_| bus.has_clients()),
                    c_string(&name),
                    c_string(&target),
                    payload,
                    None,
                )?;
                Ok(false)
            },
        )?,
    )?;
    let stringify = string_argument(lua)?;
    let scalar = scalar_argument(lua, TRIGGER_LATENT_CLIENT)?;
    let rate = ScalarArgument::new(lua, TRIGGER_LATENT_CLIENT)?;
    let bus = Rc::clone(events);
    let latent = lua.create_function(
        move |_, (event, target, payload, length, bps): (Value, Value, Value, Value, Value)| {
            if !StartupState::read(&state).latent_events_enabled() {
                crate::console::error!("TRIGGER_LATENT_CLIENT_EVENT_INTERNAL requires setr sv_enableNetEventReassembly true");
                return Ok(false);
            }
            let name = convert_string(&stringify, event, TRIGGER_LATENT_CLIENT, 0)?;
            let target = convert_string(&stringify, target, TRIGGER_LATENT_CLIENT, 1)?;
            let payload = convert_string(&stringify, payload, TRIGGER_LATENT_CLIENT, 2)?;
            let bps = rate.word(bps)?;
            let bytes = payload.as_bytes();
            let data = sized_buffer(&bytes, &length, &scalar, TRIGGER_LATENT_CLIENT, 2)?;
            send_client_event(
                server_events.as_ref().filter(|_| bus.has_clients()),
                c_string(&name.as_bytes()),
                c_string(&target.as_bytes()),
                data,
                Some(bps),
            )?;
            Ok(false)
        },
    )?;
    globals.raw_set("TriggerLatentClientEventInternal", latent)?;

    let raw_events = lua.create_table()?;
    lua.set_named_registry_value("raw_node_events", &raw_events)?;
    lua.set_named_registry_value(
        "raw_node_payload",
        lua.create_function(|lua, ()| {
            Ok(lua
                .app_data_ref::<Receiver>()
                .and_then(|receiver| receiver.raw_payload.borrow().clone()))
        })?,
    )?;
    lua.set_app_data(Receiver {
        subscriptions: RefCell::default(),
        raw_events,
        raw_payload: RefCell::default(),
        active: Rc::new(Cell::new(true)),
    });
    Ok(())
}

pub(super) fn send_client_event(
    transmit: Option<&mpsc::Sender<ServerEvent>>,
    name: &[u8],
    target: &[u8],
    payload: &[u8],
    latent_bps: Option<i32>,
) -> mlua::Result<()> {
    if name.is_empty() || name.len() > MAX_EVENT_NAME {
        return Err(Error::runtime(
            "client event name is empty or longer than 1024 bytes",
        ));
    }
    if payload.len() > MAX_SENT_EVENT_PAYLOAD {
        return Err(Error::runtime(format!(
            "client event {} is {} bytes, the limit is {MAX_SENT_EVENT_PAYLOAD}. Send it in smaller parts",
            String::from_utf8_lossy(name),
            payload.len()
        )));
    }
    if latent_bps.is_none() && payload.len() >= LARGE_EVENT {
        warn_large_event(name, payload.len());
    }
    let target = if target == b"-1" {
        None
    } else {
        let player = if latent_bps.is_some() {
            match strict_integer(target, TRIGGER_LATENT_CLIENT)? {
                -1 => None,
                id => Some(u16::try_from(id).ok()),
            }
        } else {
            Some(player_id(target))
        };
        match player {
            Some(None) => return Ok(()),
            player => player.flatten(),
        }
    };
    if let Some(transmit) = transmit {
        let event = match latent_bps {
            Some(bps) => ServerEvent::Latent {
                target,
                name: name.to_vec(),
                payload: payload.to_vec(),
                bps,
            },
            None => ServerEvent::Resource {
                target,
                name: name.to_vec(),
                payload: payload.to_vec(),
            },
        };
        transmit.try_send(event).map_err(|error| {
            Error::runtime(match error {
                mpsc::error::TrySendError::Full(_) => "client event queue is full",
                mpsc::error::TrySendError::Closed(_) => "client event transport stopped",
            })
        })?;
        if performance::collecting() {
            performance::sent(name, payload.len(), target.is_none());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scripting::scheduler;

    fn event_vm(events: &Rc<Events>, source: &str) -> anyhow::Result<Lua> {
        let lua = crate::scripting::test_vm_for("probe", 1, &Rc::default(), events)?;
        lua.load(source).exec()?;
        Ok(lua)
    }

    #[test]
    fn sends_large_client_events_up_to_the_packet_limit() {
        let (transmit, mut receive) = mpsc::channel(4);
        let send =
            |size, bps| send_client_event(Some(&transmit), b"large", b"1", &vec![1; size], bps);
        for bps in [None, Some(1_000_000)] {
            send(MAX_SENT_EVENT_PAYLOAD, bps).unwrap();
            assert!(matches!(
                receive.try_recv(),
                Ok(ServerEvent::Resource { payload, .. } | ServerEvent::Latent { payload, .. })
                    if payload.len() == MAX_SENT_EVENT_PAYLOAD
            ));
            let error = send(MAX_SENT_EVENT_PAYLOAD + 1, bps)
                .unwrap_err()
                .to_string();
            assert!(error.contains("client event large is"), "{error}");
        }
    }

    #[test]
    fn client_event_targets_are_read_like_c_numbers() {
        let (transmit, mut receive) = mpsc::channel(4);
        for (target, latent, expected) in [
            ("5.0", false, Some(Some(5))),
            (" 12x", false, Some(Some(12))),
            ("-1", false, Some(None)),
            ("99999999999", false, None),
            ("5.0", true, Some(Some(5))),
            ("-1.0", true, Some(None)),
            ("-5", true, None),
        ] {
            let bps = latent.then_some(1000);
            send_client_event(Some(&transmit), b"x", target.as_bytes(), b"\x90", bps).unwrap();
            let sent = receive.try_recv().ok().map(|event| match event {
                ServerEvent::Resource { target, .. } | ServerEvent::Latent { target, .. } => target,
                _ => unreachable!(),
            });
            assert_eq!(sent, expected, "{target} latent={latent}");
        }
        for (target, reason) in [
            ("abc", "invalid stoi argument"),
            ("", "invalid stoi argument"),
            ("99999999999", "stoi argument out of range"),
        ] {
            let error = send_client_event(Some(&transmit), b"x", target.as_bytes(), b"", Some(1))
                .unwrap_err()
                .to_string();
            assert!(
                error.contains(&format!("native 0000000070b35890: {reason}")),
                "{error}"
            );
        }
    }

    #[test]
    fn startup_broadcasts_do_not_fill_the_queue_without_players() -> anyhow::Result<()> {
        let lua = crate::scripting::test_vm()?;
        let globals = lua.globals();
        let events = Rc::new(Events::new(Some(crate::server::Sessions::default())));
        let (sender, mut receiver) = mpsc::channel(1);
        register(
            &lua,
            &globals,
            &events,
            Some(sender),
            StartupState::new(&crate::config::ServerConfig::default()),
        )?;
        lua.load("for i=1,512 do TriggerClientEvent('chat:addSuggestion', -1, i) end; assert(not pcall(TriggerClientEvent, '', -1))").exec()?;
        assert!(receiver.try_recv().is_err());
        Ok(())
    }

    #[test]
    fn a_loop_of_client_events_waits_for_a_busy_network_thread() -> anyhow::Result<()> {
        let lua = crate::scripting::test_vm()?;
        let globals = lua.globals();
        let events = Rc::new(Events::default());
        let (sender, mut receiver) = mpsc::channel(crate::server::QUEUE_CAPACITY);
        register(
            &lua,
            &globals,
            &events,
            Some(sender),
            StartupState::new(&crate::config::ServerConfig::default()),
        )?;
        lua.load("for i = 1, 5000 do TriggerClientEvent('chat:addSuggestion', 1, i) end")
            .exec()?;
        for _ in 0..5000 {
            assert!(receiver.try_recv().is_ok());
        }
        assert!(receiver.try_recv().is_err());
        Ok(())
    }

    #[test]
    fn client_events_validate_payloads_after_final_disconnect() -> anyhow::Result<()> {
        let lua = crate::scripting::test_vm()?;
        let globals = lua.globals();
        let events = Rc::new(Events::default());
        let (sender, receiver) = mpsc::channel(1);
        register(
            &lua,
            &globals,
            &events,
            Some(sender),
            StartupState::new(&crate::config::ServerConfig::default()),
        )?;
        drop(receiver);
        lua.load("assert(not pcall(TriggerClientEvent, 'close', -1))")
            .exec()?;
        events.disconnect_clients();
        lua.load("TriggerClientEvent('close', -1)\nassert(not pcall(TriggerClientEvent, '', -1))")
            .exec()?;
        Ok(())
    }

    #[test]
    fn empty_local_events_preserve_nested_cancellation_in_each_vm() -> anyhow::Result<()> {
        let events = Rc::new(Events::default());
        let source = r#"
            calls = 0
            AddEventHandler('inner', function(...)
                assert(select('#', ...) == 0)
                CancelEvent()
            end)
            AddEventHandler('outer', function(...)
                assert(select('#', ...) == 0)
                assert(TriggerEvent('inner') == false)
                calls = calls + 1
            end)
        "#;
        let first = event_vm(&events, source)?;
        let second = event_vm(&events, source)?;
        for bytes in [&[0x90][..], &[0xdc, 0, 0], &[0xdd, 0, 0, 0, 0]] {
            assert!(events.trigger(b"outer", bytes)?);
        }
        for lua in [first, second] {
            assert_eq!(lua.globals().get::<u32>("calls")?, 3);
        }
        Ok(())
    }

    #[test]
    fn lifecycle_events_observe_cancellation_and_discard_the_stopped_generation()
    -> anyhow::Result<()> {
        let events = Rc::new(Events::default());
        let old = event_vm(
            &events,
            r#"
AddEventHandler('onResourceStarting', function(name)
    assert(name == 'victim')
    CancelEvent()
    Wait(0)
    resumed = true
end)
AddEventHandler('onResourceListRefresh', function(...)
    assert(select('#', ...) == 0)
    refreshed = true
end)
"#,
        )?;
        assert!(!events.trigger_resource(b"onResourceStarting", "victim")?);
        assert!(events.trigger_empty(b"onResourceListRefresh")?);
        assert!(old.globals().get::<bool>("refreshed")?);
        let pending = scheduler::next_deadline(&old).unwrap();
        events.unregister("probe");
        scheduler::cancel_all(&old);
        let new = event_vm(
            &events,
            r#"
AddEventHandler('onResourceStarting', function(name)
    observed = name
end)
"#,
        )?;
        assert!(events.trigger_resource(b"onResourceStarting", "victim")?);
        scheduler::tick(&old, pending);
        assert!(old.globals().get::<Option<bool>>("resumed")?.is_none());
        assert_eq!(new.globals().get::<String>("observed")?, "victim");
        Ok(())
    }
}
