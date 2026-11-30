use mlua::{Function, Lua, Table, UserData};

use super::arguments::data_metafield;

const BINDINGS: &[(i64, &str, &str, &str)] = &[
    (0x6ccd_2564, "GetConvar", "ss", "string"),
    (0x7e8e_bfe5, "GetConvarBool", "sn", "int32"),
    (0x009e_666d, "GetConvarFloat", "sn", "float"),
    (0x935c_0ab2, "GetConvarInt", "sn", "int32"),
    (0xe5e9_ebbb, "GetCurrentResourceName", "", "string"),
    (0x804b_9f7b, "GetGameBuildNumber", "", "int32"),
    (0xe8ea_a18b, "GetGameName", "", "string"),
    (0xa4ea_0691, "GetGameTimer", "", "int64"),
    (0x98ef_f6f1, "GetHashKey", "s", "int32"),
    (0x0863_f27b, "GetNumResources", "", "int32"),
    (0x3872_46b7, "GetResourceByFindIndex", "n", "string"),
    (0x4039_b485, "GetResourceState", "s", "string"),
    (0xcf24_c52e, "IsDuplicityVersion", "", "int32"),
];

struct ResultMarker;

impl UserData for ResultMarker {}

pub(super) fn register(lua: &Lua, globals: &Table) -> mlua::Result<()> {
    let natives = lua.create_table()?;
    for &(hash, name, argument_types, result_type) in BINDINGS {
        let binding = globals.raw_get::<Function>(name)?;
        let entry = lua.create_table_with_capacity(3, 0)?;
        entry.raw_set(1, binding)?;
        entry.raw_set(2, argument_types)?;
        entry.raw_set(3, result_type)?;
        natives.raw_set(hash, entry)?;
    }
    let markers = lua.create_sequence_from(
        (0..5)
            .map(|_| lua.create_userdata(ResultMarker))
            .collect::<mlua::Result<Vec<_>>>()?,
    )?;
    let citizen: Table = lua
        .load(include_str!("invoke.lua"))
        .set_name("Startup native invoker")
        .call((natives, markers, data_metafield(lua)?))?;
    globals.raw_set("Citizen", citizen)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use anyhow::{Context, Result, ensure};

    use crate::{config::ServerConfig, resources::ResourceCatalog, scripting::ScriptRuntime};

    use super::BINDINGS;

    #[test]
    fn invokes_startup_natives_by_hash_with_stock_lua_results() -> Result<()> {
        let inventory = include_str!("../../../docs/server-native-inventory.csv");
        for &(hash, name, _, _) in BINDINGS {
            let row = format!("{name},0x{hash:08X},");
            ensure!(
                inventory.lines().any(|line| line.starts_with(&row)),
                "invalid hash for {name}"
            );
        }
        let config_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/native-invoke.toml");
        let config = ServerConfig::load(&config_path)?;
        let catalog = ResourceCatalog::discover(&config.resources_dir)?;
        let runtime = ScriptRuntime::start(&catalog, &config)?;
        let resource = runtime
            .resources
            .first()
            .context("hash probe did not start")?;
        let lua = &resource._lua;
        ensure!(
            lua.globals().get::<bool>("hash_dispatch_passed")?,
            "hash probe did not finish"
        );

        for (call, error) in [
            (
                "Citizen.InvokeNative(0x804b9f7b, Citizen.ResultAsString())",
                "native 00000000804b9f7b: result type is not a string",
            ),
            (
                "Citizen.InvokeNative(0x4039b485, nil, Citizen.ResultAsString())",
                "native 000000004039b485: Argument at index 0 was null.",
            ),
            (
                "Citizen.InvokeNative(0x98eff6f1, 42, Citizen.ResultAsInteger())",
                "native 0000000098eff6f1: arg[0]: expected pointer, got non-zero integer",
            ),
            (
                "Citizen.InvokeNative(0x98eff6f1, nil, Citizen.ResultAsInteger())",
                "native 0000000098eff6f1: Argument at index 0 was null.",
            ),
            (
                "Citizen.InvokeNative(0x804b9f7b, {}, Citizen.ResultAsInteger())",
                "native 00000000804b9f7b: invalid table argument",
            ),
        ] {
            let actual = lua
                .load(call)
                .exec()
                .expect_err("invalid native call succeeded");
            ensure!(actual.to_string().contains(error), "{actual}");
        }
        Ok(())
    }
}
