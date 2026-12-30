use std::hash::{BuildHasher, RandomState};

use mlua::{Function, Lua, LuaString, Table, ffi};

use crate::{SERVER_START, hash::rage_hash};

use super::arguments::c_string;

unsafe extern "C-unwind" {
    fn fxserver_new_cached_hash(state: *mut ffi::lua_State) -> std::ffi::c_int;
}

const HASH_CACHE_ENTRIES: usize = 256;
const HASH_CACHE_KEY_BYTES: usize = 128;

const HASH_KEY_WRAPPER: &str = r#"
local hash_bytes, entry_limit, key_limit = ...
local as_string, value_type, fail = tostring, type, error
local cache, entries = {{}}, 0

local function hash_text(text)
    local hashes = cache[1]
    local hit = hashes[text]
    if hit ~= nil then
        return hit
    end

    local hash = hash_bytes(text)
    if value_type(text) == "string" and #text <= key_limit then
        if entries == entry_limit then
            hashes, entries = {}, 0
            cache[1] = hashes
        end
        hashes[text] = hash
        entries = entries + 1
    end
    return hash
end

return function(model)
    if not model or model == 0 then
        fail("native 0000000098eff6f1: Argument at index 0 was null.", 0)
    end
    return hash_text(as_string(model))
end, hash_text, cache
"#;

pub(super) fn register(lua: &Lua, globals: &Table) -> mlua::Result<Function> {
    let (is_server, game_name, build_number) = crate::scripting::builtin::load!(
        lua,
        "Startup runtime identity",
        "return function() return 1 end, function() return 'fxserver' end, function() return 0 end"
    )?
    .call::<(Function, Function, Function)>(())?;
    globals.raw_set("IsDuplicityVersion", is_server)?;
    globals.raw_set("GetGameName", game_name)?;
    globals.raw_set("GetGameBuildNumber", build_number)?;
    globals.raw_set(
        "GetGameTimer",
        lua.create_function(|_, ()| Ok(SERVER_START.elapsed().as_millis() as i64))?,
    )?;
    let instance_id = (RandomState::new().hash_one(()) & 0x7fff) as i32;
    globals.raw_set(
        "GetInstanceId",
        lua.create_function(move |_, ()| Ok(instance_id))?,
    )?;

    let hash_bytes =
        lua.create_function(|_, model: LuaString| Ok(hash_model_name(&model.as_bytes())))?;
    let (get_hash_key, hash_text) = hash_bindings(lua, hash_bytes)?;
    globals.raw_set("GetHashKey", get_hash_key)?;
    Ok(hash_text)
}

fn hash_bindings(lua: &Lua, hash_bytes: Function) -> mlua::Result<(Function, Function)> {
    let (named, hash_text, cache) = crate::scripting::builtin::load!(
        lua,
        "GetHashKey",
        HASH_KEY_WRAPPER
    )?
    .call::<(Function, Function, Table)>((
        hash_bytes,
        HASH_CACHE_ENTRIES,
        HASH_CACHE_KEY_BYTES,
    ))?;
    let make_cached_hash = unsafe { lua.create_c_function(fxserver_new_cached_hash)? };
    Ok((make_cached_hash.call((named, cache))?, hash_text))
}

fn hash_model_name(model: &[u8]) -> i32 {
    rage_hash(c_string(model).iter().map(u8::to_ascii_lowercase)) as i32
}

#[cfg(test)]
mod tests {
    use std::{thread, time::Duration};

    use super::*;

    #[test]
    fn reports_the_stock_server_values_and_lua_types() -> mlua::Result<()> {
        let lua = Lua::new();
        register(&lua, &lua.globals())?;

        lua.load(include_str!(
            "../../../tests/fixtures/native_parity/trace.lua"
        ))
        .exec()?;
        lua.load(include_str!(
            "../../../tests/fixtures/native_parity/server.lua"
        ))
        .exec()
    }

    #[test]
    fn reports_the_pinned_stock_game_build_number() -> mlua::Result<()> {
        let lua = Lua::new();
        register(&lua, &lua.globals())?;

        lua.load(
            r##"
local result_count = select("#", GetGameBuildNumber("ignored"))
local build = GetGameBuildNumber()
assert(result_count == 1)
assert(math.type(build) == "integer" and build == 0)
"##,
        )
        .exec()
    }

    #[test]
    fn uses_one_advancing_integer_game_timer_for_multiple_lua_vms() -> mlua::Result<()> {
        let first = Lua::new();
        register(&first, &first.globals())?;
        let initial = first
            .load(
                r##"
local timer = GetGameTimer("ignored")
assert(math.type(timer) == "integer")
assert(select("#", GetGameTimer()) == 1)
return timer
"##,
            )
            .eval::<i64>()?;
        assert!(initial >= 0);

        thread::sleep(Duration::from_millis(20));

        let second = Lua::new();
        register(&second, &second.globals())?;
        let later = second.load("return GetGameTimer()").eval::<i64>()?;
        assert!(later >= initial + 20);
        assert!(first.load("return GetGameTimer()").eval::<i64>()? >= later);
        Ok(())
    }

    #[test]
    fn reports_one_stable_windows_range_instance_id_per_lua_vm() -> mlua::Result<()> {
        for _ in 0..2 {
            let lua = Lua::new();
            register(&lua, &lua.globals())?;
            lua.load(
                r##"
local instance = GetInstanceId()
assert(math.type(instance) == "integer")
assert(instance >= 0 and instance <= 32767)
assert(select("#", GetInstanceId("ignored")) == 1)
for _ = 1, 20 do
    assert(GetInstanceId() == instance)
end
"##,
            )
            .exec()?;
        }
        Ok(())
    }

    #[test]
    fn bounds_cached_model_names_and_reuses_integer_results() -> mlua::Result<()> {
        let lua = Lua::new();
        let globals = lua.globals();
        let (hash_bytes, hash_calls) = lua
            .load(
                r#"
local calls = 0
return function(text)
    calls = calls + 1
    return #text
end, function() return calls end
"#,
            )
            .eval::<(Function, Function)>()?;
        globals.raw_set("HashCalls", hash_calls)?;
        globals.raw_set("CacheEntries", HASH_CACHE_ENTRIES)?;
        globals.raw_set("CacheKeyBytes", HASH_CACHE_KEY_BYTES)?;
        let (get_hash_key, _) = hash_bindings(&lua, hash_bytes)?;
        globals.raw_set("GetHashKey", get_hash_key)?;

        lua.load(
            r#"
assert(GetHashKey("") == 0)
assert(GetHashKey("") == 0)
assert(HashCalls() == 1)

local long = string.rep("a", CacheKeyBytes + 1)
assert(GetHashKey(long) == #long)
assert(GetHashKey(long) == #long)
assert(HashCalls() == 3)

for i = 1, CacheEntries - 1 do
    local name = "model" .. i
    assert(GetHashKey(name) == #name)
end
assert(GetHashKey("") == 0)
assert(HashCalls() == CacheEntries + 2)

assert(GetHashKey("new") == 3)
assert(GetHashKey("new") == 3)
assert(GetHashKey("") == 0)
assert(HashCalls() == CacheEntries + 4)
"#,
        )
        .exec()
    }

    #[test]
    fn the_hash_in_c_matches_the_general_one_for_every_byte() {
        unsafe extern "C" {
            fn fxserver_hash_string(source: *const std::ffi::c_char) -> u32;
        }
        let mut samples: Vec<Vec<u8>> = (0..=255).map(|byte| vec![b'a', byte, b'Z']).collect();
        samples.extend([vec![], b"adder\0ignored".to_vec(), vec![0xff; 300]]);
        for mut sample in samples {
            let expected = hash_model_name(&sample);
            sample.push(0);
            let hash = unsafe { fxserver_hash_string(sample.as_ptr().cast()) };
            assert_eq!(hash as i32, expected, "{sample:?}");
        }
    }

    #[test]
    fn a_changed_string_metatable_still_reaches_tostring() -> mlua::Result<()> {
        Lua::new()
            .load(
                r#"
local methods = getmetatable("")
assert(tostring("a") == "a" and select('#', tostring("a", 2)) == 1)
methods.__tostring = function(text) return "changed " .. text end
assert(tostring("a") == "changed a")
methods.__tostring = nil
assert(tostring("a") == "a")
assert(not pcall(tostring))
"#,
            )
            .exec()
    }

    #[test]
    fn matches_the_generated_hash_wrapper_and_signed_results() -> mlua::Result<()> {
        let lua = Lua::new();
        let globals = lua.globals();
        register(&lua, &globals)?;
        lua.load(
            r#"
assert(math.type(GetHashKey("adder")) == "integer")
assert(GetHashKey("adder") == -1216765807)
assert(GetHashKey("ADDER", "ignored") == -1216765807)
assert(GetHashKey("WEAPON_PISTOL") == 453432689)
assert(GetHashKey("") == 0)
assert(GetHashKey("adder\0ignored") == -1216765807)
assert(GetHashKey("\255") == -1369070444)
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

local conversions, name = 0, "adder"
local model = setmetatable({}, {__tostring = function()
    conversions = conversions + 1
    return name
end})
tostring = function() error("wrapper must keep the original tostring") end
assert(GetHashKey(model) == -1216765807)
assert(GetHashKey(model) == -1216765807)
assert(conversions == 2)
name = "a/b"
assert(GetHashKey(model) == -1999067001)
assert(conversions == 3)

local string_metatable = getmetatable("")
string_metatable.__tostring = function() return "a/b" end
assert(GetHashKey("adder") == -1999067001)
string_metatable.__tostring = false
assert(not pcall(GetHashKey, "adder"))
string_metatable.__tostring = nil
assert(GetHashKey("adder") == -1216765807)
"#,
        )
        .exec()
    }
}
