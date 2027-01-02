use std::rc::Rc;

use mlua::{Error, Function, Lua, Table, Value};

use super::{
    arguments::{ScalarArgument, c_string, convert_string, string_argument},
    events::send_client_event,
};
use crate::scripting::ScriptResources;

pub(super) const PLAYERS_IN_RADIUS: u32 = 0x9af0_9e1f;
pub(super) const PLAYERS_IN_BUCKET: u32 = 0x95a9_6d6f;
pub(super) const GROUND_Z: u32 = 0x744f_6f52;
pub(super) const LINE_OF_SIGHT: u32 = 0x8532_95b7;
pub(super) const EVENT_IN_RADIUS: u32 = 0xbfed_2e10;
pub(super) const EVENT_IN_RADIUS_NAME: &str = "TriggerClientEventInRadiusInternal";
const EVENT_HELPER: &[u8] = b"TriggerClientEventInRadius";

impl ScalarArgument {
    pub(super) fn real(&self, value: Value) -> mlua::Result<f32> {
        Ok(match value {
            Value::Integer(value) => value as f32,
            value => f32::from_bits(self.word(value)? as u32),
        })
    }
}

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    resources: &Rc<ScriptResources>,
) -> mlua::Result<()> {
    let world = resources.world.clone();
    let slot = ScalarArgument::new(lua, PLAYERS_IN_RADIUS)?;
    globals.raw_set(
        "GetPlayersInRadius",
        lua.create_function(
            move |lua, (x, y, z, radius): (Value, Value, Value, Value)| {
                let origin = [slot.real(x)?, slot.real(y)?, slot.real(z)?];
                let radius = slot.real(radius)?;
                let players = world
                    .as_ref()
                    .map_or_else(Vec::new, |world| world.players_in_radius(origin, radius));
                lua.create_sequence_from(players)
            },
        )?,
    )?;

    let world = resources.world.clone();
    let slot = ScalarArgument::new(lua, PLAYERS_IN_BUCKET)?;
    globals.raw_set(
        "GetPlayersInBucket",
        lua.create_function(move |lua, bucket: Value| {
            let bucket = slot.word(bucket)?;
            let players = world
                .as_ref()
                .map_or_else(Vec::new, |world| world.players_in_bucket(bucket));
            lua.create_sequence_from(players)
        })?,
    )?;

    let world = resources.world.clone();
    let slot = ScalarArgument::new(lua, GROUND_Z)?;
    globals.raw_set(
        "GetGroundZ",
        lua.create_function(move |_, (x, y, z): (Value, Value, Value)| {
            let point = [slot.real(x)?, slot.real(y)?, slot.real(z)?];
            let ground = world.as_ref().and_then(|world| world.ground(point));
            if ground.is_none() {
                explain_missing_map();
            }
            Ok(ground.flatten())
        })?,
    )?;

    let world = resources.world.clone();
    let slot = ScalarArgument::new(lua, LINE_OF_SIGHT)?;
    globals.raw_set(
        "HasLineOfSight",
        lua.create_function(
            move |_, (x, y, z, to_x, to_y, to_z): (Value, Value, Value, Value, Value, Value)| {
                let from = [slot.real(x)?, slot.real(y)?, slot.real(z)?];
                let to = [slot.real(to_x)?, slot.real(to_y)?, slot.real(to_z)?];
                let clear = world
                    .as_ref()
                    .and_then(|world| world.line_of_sight(from, to));
                if clear.is_none() {
                    explain_missing_map();
                }
                Ok(i32::from(clear.unwrap_or(false)))
            },
        )?,
    )?;

    let world = resources.world.clone();
    let transmit = resources.server_events.clone();
    let bus = Rc::clone(&resources.events);
    let stringify = string_argument(lua)?;
    let slot = ScalarArgument::new(lua, EVENT_IN_RADIUS)?;
    globals.raw_set(
        EVENT_IN_RADIUS_NAME,
        lua.create_function(
            move |_,
                  (event, x, y, z, radius, payload, length): (
                Value,
                Value,
                Value,
                Value,
                Value,
                Value,
                Value,
            )| {
                let name = convert_string(&stringify, event, EVENT_IN_RADIUS, 0)?;
                let payload = convert_string(&stringify, payload, EVENT_IN_RADIUS, 5)?;
                let origin = [slot.real(x)?, slot.real(y)?, slot.real(z)?];
                let radius = slot.real(radius)?;
                let length = usize::try_from(slot.word(length)?).unwrap_or(usize::MAX);
                let payload = payload.as_bytes();
                let payload = payload.get(..length).ok_or_else(|| {
                    Error::runtime("the payload is shorter than its given length")
                })?;
                let players = world
                    .as_ref()
                    .map_or_else(Vec::new, |world| world.players_in_radius(origin, radius));
                let transmit = transmit.as_ref().filter(|_| bus.has_clients());
                let name = name.as_bytes();
                for player in &players {
                    let target = player.to_string();
                    send_client_event(transmit, c_string(&name), target.as_bytes(), payload, None)?;
                }
                Ok(players.len())
            },
        )?,
    )
}

fn explain_missing_map() {
    static EXPLAINED: std::sync::Once = std::sync::Once::new();
    EXPLAINED.call_once(|| {
        crate::console::error!(
            "HasLineOfSight and GetGroundZ do not work because no map is loaded. Add to server.cfg: set onesync on, set sv_mapNatives true. Then restart the server."
        );
    });
}

pub(super) fn helper(lua: &Lua, name: &[u8], decoy: &Value) -> mlua::Result<Option<Function>> {
    if name == b"SetPlayerDecoy"
        && let Value::Function(native) = decoy
    {
        return lua
            .load(
                r#"
local native, type = ...
return function(player, duration, x, ...)
    if type(x) == "vector3" then return native(player, duration, x.x, x.y, x.z, ...) end
    return native(player, duration, x, ...)
end"#,
            )
            .set_name("=SetPlayerDecoy")
            .call((native, lua.globals().get::<Function>("type")?))
            .map(Some);
    }
    if name != EVENT_HELPER {
        return Ok(None);
    }
    lua.load(include_str!("nearby.lua"))
        .set_name("=TriggerClientEventInRadius")
        .call(())
        .map(Some)
}
