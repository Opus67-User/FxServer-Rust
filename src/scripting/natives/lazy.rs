use std::{collections::HashMap, sync::LazyLock};

use mlua::{Function, Lua, Result, Table, Value, chunk::ChunkMode};

const PRESENT_AT_START: [&str; 5] = [
    "GetCurrentResourceName",
    "GetNumResourceMetadata",
    "GetPlayerEndpoint",
    "IsDuplicityVersion",
    "RegisterResourceAsEventHandler",
];
const OWN_WRAPPER: &str = "FormatStackTrace";

struct Wrapper {
    line: usize,
    parameters: usize,
}

static WRAPPERS: LazyLock<HashMap<&str, Wrapper>> = LazyLock::new(|| {
    include_str!("wrappers.txt")
        .lines()
        .filter_map(|row| {
            let mut fields = row.split(' ');
            let name = fields.next()?;
            let line = fields.next()?.parse().ok()?;
            let parameters = fields.next()?.parse().ok()?;
            Some((name, Wrapper { line, parameters }))
        })
        .collect()
});

fn wrap(lua: &Lua, natives: &Table, name: &str) -> Result<Function> {
    let Some(wrapper) = WRAPPERS.get(name).filter(|_| name != OWN_WRAPPER) else {
        return natives.raw_get(name);
    };
    let parameters: Vec<_> = (0..wrapper.parameters).map(|i| format!("p{i}")).collect();
    let parameters = parameters.join(", ");
    let source = format!(
        "{}return function({parameters})\n\treturn {name}({parameters})\nend",
        "\n".repeat(wrapper.line - 1)
    );
    lua.load(source)
        .set_name(format!("@{name}.lua"))
        .set_mode(ChunkMode::Text)
        .set_environment(natives.clone())
        .call(())
}

pub(in crate::scripting) fn install(lua: &Lua, direct: bool) -> Result<()> {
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
    {
        if let Value::Function(native) = globals.raw_get(name)? {
            natives.raw_set(name, native)?;
            globals.raw_set(name, Value::Nil)?;
        }
    }
    let compile = lua.create_function({
        let natives = natives.clone();
        move |lua, name: mlua::LuaString| {
            if direct {
                return natives.raw_get(name);
            }
            wrap(lua, &natives, &name.to_str()?)
        }
    })?;
    for name in PRESENT_AT_START {
        globals.raw_set(name, compile.call::<Function>(name)?)?;
    }
    globals.raw_set(
        "GetPlayerEP",
        globals.raw_get::<Function>("GetPlayerEndpoint")?,
    )?;
    let index: Function = crate::scripting::builtin::LAZY_NATIVES.load(lua)?.call((
        natives,
        globals.raw_get::<Function>("rawget")?,
        globals.raw_get::<Function>("rawset")?,
        compile,
    ))?;
    let metatable: Table = lua.create_table()?;
    metatable.raw_set("__index", index)?;
    globals.set_metatable(Some(metatable))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_native_has_a_wrapper() {
        for (_, name, ..) in crate::scripting::natives::native_signatures() {
            assert!(WRAPPERS.contains_key(name), "{name}");
        }
    }
}
