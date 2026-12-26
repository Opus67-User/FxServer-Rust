mod connection;

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    rc::{Rc, Weak},
};

use mlua::{Error, Function, Lua, LuaString, MultiValue, Table, Value};
use tokio::sync::mpsc;

use crate::{
    config::{SharedStartupState, StartupState},
    server::{ClientEvent, ConnectionRequest, MAX_EVENT_NAME, MAX_SENT_EVENT_PAYLOAD, ServerEvent},
};

use super::{
    arguments::{c_string, convert_string, scalar_argument, string_argument},
    references::References,
};
use crate::scripting::library::expose_upvalues;
use crate::scripting::{builtin, csharp::Host, messagepack, scheduler};

const TRIGGER: u32 = 0x9131_0870;
const TRIGGER_CLIENT: u32 = 0x2f7a_49e6;
const TRIGGER_LATENT_CLIENT: u32 = 0x70b3_5890;
const REGISTER: u32 = 0xd233_a168;
const VOID_RESULT_SENTINEL: i64 = 0x7fed_cafe;
const MAX_DISPATCH_DEPTH: usize = 32;

#[derive(Clone)]
struct Route {
    resource: Rc<str>,
    target: Target,
    active: Rc<Cell<bool>>,
}

#[derive(Clone)]
enum Target {
    Script(Script),
    Host(Weak<Host>),
}

#[derive(Clone)]
struct Script {
    handler: Function,
    network_names: Table,
    raw_node_events: Table,
}

struct Receiver {
    deliver: Function,
    subscriptions: Table,
    network_names: Table,
    raw_node_events: Table,
    active: Rc<Cell<bool>>,
}

#[derive(Default)]
pub(in crate::scripting) struct Events {
    pub(in crate::scripting) host: RefCell<Weak<Host>>,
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

    fn has_clients(&self) -> bool {
        !self.clients_disconnected.get()
            && self
                .sessions
                .as_ref()
                .is_none_or(|sessions| sessions.connected_count() > 0)
    }

    pub(in crate::scripting) fn disconnect_clients(&self) {
        self.clients_disconnected.set(true);
    }

    fn register(&self, lua: &Lua, resource: &Rc<str>, event: &[u8]) -> mlua::Result<()> {
        let receiver = lua
            .app_data_ref::<Receiver>()
            .expect("event receiver registered");
        if !receiver.active.get() {
            return Ok(());
        }
        let name = lua.create_string(event)?;
        if receiver
            .subscriptions
            .raw_get::<Option<bool>>(&name)?
            .is_some()
        {
            return Ok(());
        }
        receiver.subscriptions.raw_set(name, true)?;
        let mut routes = self.routes.borrow_mut();
        Rc::make_mut(routes.entry(event.to_vec()).or_default()).push(Route {
            resource: Rc::clone(resource),
            target: Target::Script(Script {
                handler: receiver.deliver.clone(),
                network_names: receiver.network_names.clone(),
                raw_node_events: receiver.raw_node_events.clone(),
            }),
            active: Rc::clone(&receiver.active),
        });
        Ok(())
    }

    pub(in crate::scripting) fn register_host(&self, resource: &Rc<str>, event: &[u8]) {
        let mut routes = self.routes.borrow_mut();
        let routes = Rc::make_mut(routes.entry(event.to_vec()).or_default());
        let known = routes
            .iter()
            .any(|route| route.resource == *resource && matches!(route.target, Target::Host(_)));
        if !known {
            routes.push(Route {
                resource: Rc::clone(resource),
                target: Target::Host(self.host.borrow().clone()),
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

    pub(in crate::scripting) fn trigger_network(&self, event: &ClientEvent) {
        if matches!(
            event.name.as_slice(),
            b"playerConnecting" | b"playerJoining" | b"playerDropped" | b"onPlayerNameChanged"
        ) {
            return;
        }
        if let Err(error) = self.dispatch(&event.name, &event.payload, Some(event.source), None) {
            crate::console::error!("could not dispatch a client resource event: {error:#}");
        }
    }

    pub(in crate::scripting) fn trigger_connecting(&self, request: ConnectionRequest) {
        if request.notices.is_closed() {
            return;
        }
        let name = request.name.clone();
        let source = request.source;
        let connection = connection::Connection::new(request);
        let allowed = self
            .dispatch_with(b"playerConnecting", true, None, |route| {
                route.deliver_connecting(source, &name, &connection)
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
        let Some(callback) = callback else {
            return Ok(());
        };
        let Some(lua) = callback.weak_lua().try_upgrade() else {
            return Ok(());
        };
        let Ok(parsed) = serde_json::from_str::<serde_json::Value>(raw) else {
            return Ok(());
        };
        let payload = rmp_serde::to_vec(&(parsed,)).map_err(Error::external)?;
        let Value::Table(args) = messagepack::unpack(&lua, &payload)? else {
            return Ok(());
        };
        scheduler::run_immediate(&lua, callback.bind((args.raw_get::<Value>(1)?, raw))?)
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
        if !self.active.get() {
            return Ok(());
        }
        let script = match &self.target {
            Target::Script(script) => script,
            Target::Host(host) => {
                let source = source.map(|id| format!("net:{id}")).unwrap_or_default();
                return self.deliver_host(host, event, payload, &source);
            }
        };
        let Some(lua) = script.handler.weak_lua().try_upgrade() else {
            return Ok(());
        };
        let name = lua.create_string(event)?;
        let (args, count) = if source.is_some() {
            if script.network_names.raw_get::<Option<bool>>(&name)? != Some(true) {
                return Ok(());
            }
            let (args, count) = messagepack::unpack_network(&lua, payload)?;
            (Value::Table(args), Some(count))
        } else if matches!(payload, [0x90] | [0xdc, 0, 0] | [0xdd, 0, 0, 0, 0]) {
            (Value::Table(lua.create_table()?), None)
        } else {
            (messagepack::unpack(&lua, payload)?, None)
        };
        let payload = script
            .raw_node_events
            .contains_key(&name)?
            .then(|| lua.create_string(payload))
            .transpose()?;
        self.deliver_arguments(
            script,
            &lua,
            event,
            name,
            (args, count, payload),
            source.map(u32::from),
        )
    }

    fn deliver_internal(&self, event: &[u8], payload: &[u8], source: u32) -> mlua::Result<()> {
        if !self.active.get() {
            return Ok(());
        }
        let script = match &self.target {
            Target::Script(script) => script,
            Target::Host(host) => {
                return self.deliver_host(host, event, payload, &format!("internal-net:{source}"));
            }
        };
        let Some(lua) = script.handler.weak_lua().try_upgrade() else {
            return Ok(());
        };
        let args = messagepack::unpack(&lua, payload)?;
        self.deliver_arguments(
            script,
            &lua,
            event,
            lua.create_string(event)?,
            args,
            Some(source),
        )
    }

    fn deliver_connecting(
        &self,
        source: u32,
        name: &str,
        connection: &Rc<RefCell<connection::Connection>>,
    ) -> mlua::Result<()> {
        if !self.active.get() {
            return Ok(());
        }
        let event = b"playerConnecting";
        let script = match &self.target {
            Target::Script(script) => script,
            Target::Host(host) => {
                let Some(lua) = host.upgrade().and_then(|host| host.lua(&self.resource)) else {
                    return Ok(());
                };
                let arguments = connection::arguments(&lua, &self.resource, name, connection)?;
                let arguments = arguments.sequence_values().collect::<mlua::Result<_>>()?;
                let payload = messagepack::pack_local(&lua, arguments)?;
                return self.deliver_host(host, event, &payload, &format!("internal-net:{source}"));
            }
        };
        let Some(lua) = script.handler.weak_lua().try_upgrade() else {
            return Ok(());
        };
        let arguments = connection::arguments(&lua, &self.resource, name, connection)?;
        self.deliver_arguments(
            script,
            &lua,
            event,
            lua.create_string(event)?,
            (arguments, 3),
            Some(source),
        )
    }

    fn deliver_host(
        &self,
        host: &Weak<Host>,
        event: &[u8],
        payload: &[u8],
        source: &str,
    ) -> mlua::Result<()> {
        let Some(host) = host.upgrade() else {
            return Ok(());
        };
        host.event(&self.resource, event, payload, source)
            .map_err(Error::external)
    }

    fn deliver_arguments(
        &self,
        script: &Script,
        lua: &Lua,
        event: &[u8],
        name: LuaString,
        args: impl mlua::IntoLuaMulti,
        source: Option<u32>,
    ) -> mlua::Result<()> {
        let globals = lua.globals();
        let previous = globals.raw_get::<Value>("source")?;
        if let Some(source) = source {
            globals.raw_set("source", source)?;
        } else {
            globals.raw_set("source", "")?;
        }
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
        let result = script.handler.call::<()>((name, args));
        let restore = globals.raw_set("source", previous);
        result.and(restore)
    }
}

fn trigger_result(allowed: bool) -> Value {
    if allowed {
        Value::Integer(VOID_RESULT_SENTINEL)
    } else {
        Value::Boolean(false)
    }
}

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    resource: &str,
    events: &Rc<Events>,
    references: &Rc<References>,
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

    let resource: Rc<str> = Rc::from(resource);
    let bus = Rc::clone(events);
    let stringify = string_argument(lua)?;
    let owner = Rc::clone(&resource);
    let register_event = lua.create_function(move |lua, name: Value| {
        let name = convert_string(&stringify, name, REGISTER, 0)?;
        bus.register(lua, &owner, c_string(&name.as_bytes()))?;
        Ok(false)
    })?;
    globals.raw_set("RegisterResourceAsEventHandler", &register_event)?;

    let owner = Rc::clone(&resource);
    let registry = Rc::clone(references);
    let bus = Rc::clone(events);
    let stringify = string_argument(lua)?;
    let length_slot = scalar_argument(lua, TRIGGER)?;
    globals.raw_set(
        "TriggerEventInternal",
        lua.create_function(move |_, (event, payload, length): (Value, Value, Value)| {
            let event = convert_string(&stringify, event, TRIGGER, 0)?;
            let payload = convert_string(&stringify, payload, TRIGGER, 1)?;
            let length = length_slot.call::<i32>(length)? as u32 as usize;
            let bytes = payload.as_bytes();
            let data = bytes
                .get(..length)
                .filter(|data| data.len() <= messagepack::MAX_BYTES)
                .ok_or_else(|| {
                    Error::runtime("local event payload length exceeds its input or limit")
                })?;
            let event = event.as_bytes();
            registry
                .scope(Some(&owner), || bus.trigger(c_string(&event), data))
                .map(trigger_result)
        })?,
    )?;

    let owner = Rc::clone(&resource);
    let registry = Rc::clone(references);
    let bus = Rc::clone(events);
    let stringify = string_argument(lua)?;
    globals.raw_set(
        "TriggerEvent",
        lua.create_function(move |lua, (event, args): (Value, MultiValue)| {
            if args.is_empty() {
                let event = convert_string(&stringify, event, TRIGGER, 0)?;
                let event = event.as_bytes();
                return registry
                    .scope(Some(&owner), || bus.trigger_empty(c_string(&event)))
                    .map(trigger_result);
            }
            let payload = messagepack::pack_for(lua, args)?;
            let event = convert_string(&stringify, event, TRIGGER, 0)?;
            let event = event.as_bytes();
            registry
                .scope(Some(&owner), || bus.trigger(c_string(&event), &payload))
                .map(trigger_result)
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
                let length = length_slot.call::<i32>(length)? as u32 as usize;
                let name = name.as_bytes();
                let target = target.as_bytes();
                let payload = payload.as_bytes();
                let payload = payload.get(..length).ok_or_else(|| {
                    Error::runtime("client event payload length exceeds its input")
                })?;
                send_client_event(
                    transmit.as_ref().filter(|_| bus.has_clients()),
                    c_string(&name),
                    c_string(&target),
                    payload,
                    None,
                )?;
                Ok(Value::Integer(VOID_RESULT_SENTINEL))
            },
        )?,
    )?;
    let stringify = string_argument(lua)?;
    let bus = Rc::clone(events);
    let transmit = server_events.clone();
    globals.raw_set(
        "TriggerClientEvent",
        lua.create_function(
            move |lua, (event, target, args): (Value, Value, MultiValue)| {
                let name = convert_string(&stringify, event, TRIGGER_CLIENT, 0)?;
                let target = convert_string(&stringify, target, TRIGGER_CLIENT, 1)?;
                let payload = messagepack::pack_for(lua, args)?;
                send_client_event(
                    transmit.as_ref().filter(|_| bus.has_clients()),
                    c_string(&name.as_bytes()),
                    c_string(&target.as_bytes()),
                    &payload,
                    None,
                )?;
                Ok(Value::Integer(VOID_RESULT_SENTINEL))
            },
        )?,
    )?;

    let stringify = string_argument(lua)?;
    let scalar = scalar_argument(lua, TRIGGER_LATENT_CLIENT)?;
    let bus = Rc::clone(events);
    let latent = lua.create_function(
        move |_, (event, target, payload, length, bps): (Value, Value, Value, Value, Value)| {
            if !StartupState::read(&state).latent_events_enabled() {
                crate::console::error!("TRIGGER_LATENT_CLIENT_EVENT_INTERNAL requires setr sv_enableNetEventReassembly true");
                return Ok(Value::Integer(VOID_RESULT_SENTINEL));
            }
            let name = convert_string(&stringify, event, TRIGGER_LATENT_CLIENT, 0)?;
            let target = convert_string(&stringify, target, TRIGGER_LATENT_CLIENT, 1)?;
            let payload = convert_string(&stringify, payload, TRIGGER_LATENT_CLIENT, 2)?;
            let length = scalar.call::<i32>(length)? as u32 as usize;
            let bps = scalar.call::<i32>(bps)?;
            let bytes = payload.as_bytes();
            let data = bytes.get(..length).ok_or_else(|| {
                Error::runtime("latent client event payload length exceeds its input")
            })?;
            send_client_event(
                server_events.as_ref().filter(|_| bus.has_clients()),
                c_string(&name.as_bytes()),
                c_string(&target.as_bytes()),
                data,
                Some(bps),
            )?;
            Ok(Value::Integer(VOID_RESULT_SENTINEL))
        },
    )?;
    let tonumber: Function = globals.raw_get("tonumber")?;
    let trigger = latent.clone();
    globals.raw_set("TriggerLatentClientEventInternal", latent)?;
    globals.raw_set(
        "TriggerLatentClientEvent",
        lua.create_function(
            move |lua, (event, target, bps, args): (Value, Value, Value, MultiValue)| {
                let payload = messagepack::pack_for(lua, args)?;
                let bps = tonumber.call::<Value>(bps)?;
                trigger.call::<Value>((
                    event,
                    target,
                    lua.create_string(&payload)?,
                    payload.len(),
                    bps,
                ))
            },
        )?,
    )?;

    let run_handler = lua.create_function(move |lua, handler: Function| {
        if let Err(error) = scheduler::run_immediate(lua, handler) {
            crate::console::line(
                &format!("script:{resource}"),
                format_args!("resource {resource:?} local event handler failed: {error:#}"),
                true,
            );
        }
        Ok(())
    })?;
    let network_names = lua.create_table()?;
    let raw_node_events = lua.create_table()?;
    let (add, remove, deliver, net, resolve_export, add_node, handlers): (
        Function,
        Function,
        Function,
        Function,
        Function,
        Function,
        Table,
    ) = builtin::EVENTS
        .load(lua)?
        .call((run_handler, register_event, &network_names))?;
    lua.set_named_registry_value("raw_node_events", &raw_node_events)?;
    lua.set_named_registry_value("add_node_event_handler", add_node)?;
    lua.set_named_registry_value("resolve_event_export", resolve_export)?;
    let handlers = ("eventHandlers", Value::Table(handlers));
    let environment = ("_ENV", Value::Table(globals.clone()));
    let ignored = ("ignoreNetEvent", Value::Table(lua.create_table()?));
    let fail = ("error", globals.raw_get::<Value>("error")?);
    let key = ("eventKey", Value::Integer(0));
    expose_upvalues(lua, &add, &[handlers.clone(), key, environment.clone()])?;
    expose_upvalues(lua, &remove, &[fail, handlers.clone()])?;
    expose_upvalues(lua, &net, &[ignored, handlers, environment])?;
    globals.raw_set("AddEventHandler", add)?;
    globals.raw_set("RemoveEventHandler", remove)?;
    globals.raw_set("RegisterNetEvent", &net)?;
    globals.raw_set("RegisterServerEvent", net)?;
    lua.set_app_data(Receiver {
        deliver,
        subscriptions: lua.create_table()?,
        network_names,
        raw_node_events,
        active: Rc::new(Cell::new(true)),
    });
    Ok(())
}

fn send_client_event(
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
    let target = if target == b"-1" {
        None
    } else {
        let Some(id) = std::str::from_utf8(target)
            .ok()
            .and_then(|value| value.parse::<u16>().ok())
        else {
            return Ok(());
        };
        Some(id)
    };
    if let Some(transmit) = transmit {
        let name = name.to_vec();
        let payload = payload.to_vec();
        let event = match latent_bps {
            Some(bps) => ServerEvent::Latent {
                target,
                name,
                payload,
                bps,
            },
            None => ServerEvent::Resource {
                target,
                name,
                payload,
            },
        };
        transmit.try_send(event).map_err(|error| {
            Error::runtime(match error {
                mpsc::error::TrySendError::Full(_) => "client event queue is full",
                mpsc::error::TrySendError::Closed(_) => "client event transport stopped",
            })
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event_vm(events: &Rc<Events>, source: &str) -> anyhow::Result<Lua> {
        let lua = crate::scripting::new_vm()?;
        let globals = lua.globals();
        globals.raw_set("Citizen", lua.create_table()?)?;
        scheduler::register(&lua)?;
        register(
            &lua,
            &globals,
            "probe",
            events,
            &Rc::default(),
            None,
            StartupState::new(&crate::config::ServerConfig::default()),
        )?;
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
    fn startup_broadcasts_do_not_fill_the_queue_without_players() -> anyhow::Result<()> {
        let lua = crate::scripting::new_vm()?;
        let globals = lua.globals();
        globals.raw_set("Citizen", lua.create_table()?)?;
        scheduler::register(&lua)?;
        let events = Rc::new(Events::new(Some(crate::server::Sessions::default())));
        let (sender, mut receiver) = mpsc::channel(1);
        register(
            &lua,
            &globals,
            "probe",
            &events,
            &Rc::default(),
            Some(sender),
            StartupState::new(&crate::config::ServerConfig::default()),
        )?;
        lua.load("for i=1,512 do TriggerClientEvent('chat:addSuggestion', -1, i) end; assert(not pcall(TriggerClientEvent, '', -1))").exec()?;
        assert!(receiver.try_recv().is_err());
        Ok(())
    }

    #[test]
    fn client_events_validate_payloads_after_final_disconnect() -> anyhow::Result<()> {
        let lua = crate::scripting::new_vm()?;
        let globals = lua.globals();
        globals.raw_set("Citizen", lua.create_table()?)?;
        scheduler::register(&lua)?;
        let events = Rc::new(Events::default());
        let (sender, receiver) = mpsc::channel(1);
        register(
            &lua,
            &globals,
            "probe",
            &events,
            &Rc::default(),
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
        scheduler::tick(&old, "probe", pending);
        assert!(old.globals().get::<Option<bool>>("resumed")?.is_none());
        assert_eq!(new.globals().get::<String>("observed")?, "victim");
        Ok(())
    }
}
