use mlua::{Function, Lua, Result, Table, Value};

const PRESENT_AT_START: [&str; 5] = [
    "GetCurrentResourceName",
    "GetNumResourceMetadata",
    "GetPlayerEndpoint",
    "IsDuplicityVersion",
    "RegisterResourceAsEventHandler",
];

pub(in crate::scripting) fn install(lua: &Lua) -> Result<()> {
    let globals = lua.globals();
    let natives = lua.create_table()?;
    let aliases = include_str!("../../../docs/server-native-inventory.csv")
        .lines()
        .skip(1)
        .filter_map(|row| row.split(',').nth(2))
        .flat_map(|aliases| aliases.split('|'))
        .filter(|alias| !alias.is_empty());
    for name in super::native_signatures()
        .map(|(_, name, ..)| name)
        .chain(aliases)
        .filter(|name| !PRESENT_AT_START.contains(name))
    {
        if let Value::Function(native) = globals.raw_get(name)? {
            natives.raw_set(name, native)?;
            globals.raw_set(name, Value::Nil)?;
        }
    }
    let index: Function = crate::scripting::builtin::LAZY_NATIVES
        .load(lua)?
        .call((natives, globals.raw_get::<Function>("rawset")?))?;
    let metatable: Table = lua.create_table()?;
    metatable.raw_set("__index", index)?;
    globals.set_metatable(Some(metatable))
}
