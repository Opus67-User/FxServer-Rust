use std::sync::atomic::{AtomicBool, Ordering};

use mlua::{Function, Lua, Table};

use super::arguments::string_argument;

pub(super) const BINDINGS: [(i64, &str, &str, &str); 5] = [
    (
        0x4294_61c3,
        "CanPlayerStartCommerceSession",
        "s",
        "CAN_PLAYER_START_COMMERCE_SESSION is deprecated.",
    ),
    (
        0x167a_ba27,
        "DoesPlayerOwnSku",
        "sn",
        "DOES_PLAYER_OWN_SKU is deprecated. Use DOES_PLAYER_OWN_SKU_EXT instead.",
    ),
    (
        0xbefe_93f4,
        "IsPlayerCommerceInfoLoaded",
        "s",
        "IS_PLAYER_COMMERCE_INFO_LOADED is deprecated. Use IS_PLAYER_COMMERCE_INFO_LOADED_EXT instead.",
    ),
    (
        0xa8f6_3eab,
        "LoadPlayerCommerceData",
        "s",
        "LOAD_PLAYER_COMMERCE_DATA is deprecated. Use LOAD_PLAYER_COMMERCE_DATA_EXT instead.",
    ),
    (
        0x96f9_3cce,
        "RequestPlayerCommerceSession",
        "sn",
        "REQUEST_PLAYER_COMMERCE_SESSION is deprecated.",
    ),
];

static WARNED: [AtomicBool; BINDINGS.len()] = [const { AtomicBool::new(false) }; BINDINGS.len()];

pub(super) fn register(lua: &Lua, globals: &Table) -> mlua::Result<()> {
    for (index, (_, name, _, warning)) in BINDINGS.iter().copied().enumerate() {
        let dispatch = lua.create_function(move |_, ()| {
            if !WARNED[index].swap(true, Ordering::Relaxed) {
                crate::console::error!("Warning: [natives] {warning}");
            }
            Ok(0)
        })?;
        globals.raw_set(name, dispatch)?;
    }
    Ok(())
}

pub(super) fn register_wrappers(lua: &Lua, globals: &Table, citizen: &Table) -> mlua::Result<()> {
    let invoke = citizen.raw_get::<Function>("InvokeNative")?;
    let stringify = string_argument(lua)?;
    for (hash, name, arguments, _) in BINDINGS {
        let source = if arguments == "sn" {
            "local invoke, hash, stringify = ...; return function(player, sku) return invoke(hash, stringify(player), sku) end"
        } else {
            "local invoke, hash, stringify = ...; return function(player) return invoke(hash, stringify(player)) end"
        };
        let wrapper = lua
            .load(source)
            .set_name(name)
            .call::<Function>((&invoke, hash, &stringify))?;
        globals.raw_set(name, wrapper)?;
    }
    Ok(())
}
