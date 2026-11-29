use std::ffi::c_char;

use mlua::{Function, Lua, LuaString, Table};

pub(super) fn register(lua: &Lua, globals: &Table) -> mlua::Result<()> {
    globals.raw_set(
        "IsDuplicityVersion",
        lua.create_function(|_, ()| Ok(1_i32))?,
    )?;
    globals.raw_set("GetGameName", lua.create_function(|_, ()| Ok("fxserver"))?)?;

    // Keep the Lua wrapper's coercion and error result at the Lua boundary.
    let get_hash_key = lua
        .load(
            r#"
local hash_bytes = ...
local as_string = tostring
local fail = error

return function(model)
    if model == nil or model == false or model == 0 then
        fail("native 0000000098eff6f1: Argument at index 0 was null.", 0)
    end
    return hash_bytes(as_string(model))
end
"#,
        )
        .set_name("GetHashKey")
        .call::<Function>(
            lua.create_function(|_, model: LuaString| Ok(hash_model_name(&model.as_bytes())))?,
        )?;
    globals.raw_set("GetHashKey", get_hash_key)
}

fn hash_model_name(model: &[u8]) -> i32 {
    let mut hash = 0_u32;
    for byte in model.iter().copied().take_while(|&byte| byte != 0) {
        // The server's C-string hash uses ASCII folding and C char signedness.
        let byte = byte.to_ascii_lowercase() as c_char;
        hash = hash.wrapping_add(byte as u32);
        hash = hash.wrapping_mul(1025);
        hash ^= hash >> 6;
    }
    hash = hash.wrapping_mul(9);
    hash ^= hash >> 11;
    hash.wrapping_mul(32769) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_the_stock_server_values_and_lua_types() -> mlua::Result<()> {
        let lua = Lua::new();
        register(&lua, &lua.globals())?;

        lua.load(
            r#"
assert(math.type(IsDuplicityVersion()) == "integer")
assert(IsDuplicityVersion() == 1)
assert(select('#', IsDuplicityVersion(false, "ignored")) == 1)
assert(GetGameName() == "fxserver")
assert(GetGameName("ignored") == "fxserver")
assert(IsGameEnhancedVersion == nil)
"#,
        )
        .exec()
    }

    #[test]
    fn matches_the_generated_hash_wrapper_and_signed_results() -> mlua::Result<()> {
        let lua = Lua::new();
        let globals = lua.globals();
        register(&lua, &globals)?;
        let high_byte_hash = if c_char::MIN == 0 {
            -944_632_035
        } else {
            -1_369_070_444
        };
        globals.set("high_byte_hash", high_byte_hash)?;

        lua.load(
            r#"
assert(math.type(GetHashKey("adder")) == "integer")
assert(GetHashKey("adder") == -1216765807)
assert(GetHashKey("ADDER", "ignored") == -1216765807)
assert(GetHashKey("WEAPON_PISTOL") == 453432689)
assert(GetHashKey("") == 0)
assert(GetHashKey("adder\0ignored") == -1216765807)
assert(GetHashKey("\255") == high_byte_hash)
assert(GetHashKey("a/b") == -1999067001)
assert(GetHashKey("a\\b") == -2044149260)
assert(GetHashKey('"adder"') == -933239872)
assert(GetHashKey(123) == 699981744)
assert(GetHashKey(true) == -1292674011)
assert(GetHashKey("0") == 1849449579)

local failure = "native 0000000098eff6f1: Argument at index 0 was null."
local function assert_null(...)
    local ok, message = pcall(GetHashKey, ...)
    assert(not ok and message == failure)
end

assert_null()
assert_null(nil)
assert_null(false)
assert_null(0)
assert_null(-0.0)

local model = setmetatable({}, {__tostring = function() return "adder" end})
tostring = function() error("wrapper must keep the original tostring") end
assert(GetHashKey(model) == -1216765807)
"#,
        )
        .exec()
    }
}
