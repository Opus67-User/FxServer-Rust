use std::sync::LazyLock;

use mlua::{Lua, Result, Table, Value};

const ALWAYS_WRAPPED: &str = "
    AddConvarChangeListener AddStateBagChangeHandler CreateColshapePolygon DeleteEntity
    FormatStackTrace GetEntitiesInRadius GetPlayerWeaponDefenseModifier_2
    GetGroundZ GetPlayersInBucket GetPlayersInRadius HasLineOfSight
    GetVehicleDashboardColour GetVehicleInteriorColour IsVehicleWindowIntact
    PerformHttpRequestInternal PerformHttpRequestInternalEx RegisterCommand
    RegisterConsoleListener RegisterResourceBuildTaskFactory RemoveBlip ScanResourceRoot
    SetHttpHandler SetPedComponentVariation SetStateBagValue TriggerClientEventInternal
    TriggerClientEventInRadiusInternal TriggerEventInternal TriggerLatentClientEventInternal
";

pub(in crate::scripting) const NAMED: &str = "resource.named_natives";

static ALIASES: LazyLock<Vec<&str>> = LazyLock::new(|| {
    include_str!("../../../docs/server-native-inventory.csv")
        .lines()
        .skip(1)
        .filter_map(|row| row.split(',').nth(2))
        .flat_map(|aliases| aliases.split('|'))
        .filter(|alias| !alias.is_empty())
        .collect()
});

pub(in crate::scripting) fn remember(lua: &Lua) -> Result<()> {
    let globals = lua.globals();
    let natives = lua.create_table()?;
    for (_, name, ..) in super::native_signatures() {
        natives.raw_set(name, globals.raw_get::<Value>(name)?)?;
    }
    lua.set_named_registry_value(NAMED, natives)
}

pub(in crate::scripting) fn install(lua: &Lua, direct: bool) -> Result<()> {
    let globals = lua.globals();
    let natives = lua.create_table()?;
    let decoy: Value = globals.raw_get("SetPlayerDecoy")?;
    for name in super::native_signatures()
        .map(|(_, name, ..)| name)
        .chain(ALIASES.iter().copied())
    {
        if let Value::Function(native) = globals.raw_get(name)? {
            if direct {
                natives.raw_set(name, native)?;
            }
            globals.raw_set(name, Value::Nil)?;
        }
    }
    crate::scripting::native_functions::compact_table(lua, &globals)?;
    let citizen: Table = globals.raw_get("Citizen")?;
    crate::scripting::library::add(lua, &citizen, "LoadNative", move |lua, _, arguments| {
        let name = crate::scripting::library::called_name(lua);
        let native = crate::scripting::library::string(lua, &name, 1, &arguments)?;
        let wrapped = ALWAYS_WRAPPED
            .split_whitespace()
            .any(|name| name.as_bytes() == native.as_bytes().as_ref());
        if direct
            && !wrapped
            && let Value::Function(native) = natives.raw_get(&native)?
        {
            return Ok(Value::Function(native));
        }
        if let Some(helper) = super::nearby::helper(lua, &native.as_bytes(), &decoy)? {
            return Ok(Value::Function(helper));
        }
        super::wrapper_source(&native.as_bytes())
            .map(|source| lua.create_string(source).map(Value::String))
            .transpose()
            .map(|source| source.unwrap_or(Value::Nil))
    })
}
