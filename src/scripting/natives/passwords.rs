use bcrypt::{Version, hash_with_result};
use mlua::{Function, Lua, LuaString, Table, Value};

use super::arguments::{c_string, string_argument};

const BCRYPT_COST: u32 = 11;
const BCRYPT_PASSWORD_BYTES: usize = 72;
const STOCK_COST_ERROR: &[u8] = br"Invalid bcrypt work factor in make_bcrypt:C:\gl\builds\cfx-fivem-3\code\vendor\botan_sv\src\botan_all.cpp";

const PASSWORD_WRAPPERS: &str = r#"
local hash_bytes, verify_bytes, native_string = ...
local fail = error

return function(password)
    password = native_string(password)
    if password == nil then
        fail("native 0000000023473ea4: Argument at index 0 was null.", 0)
    end
    return hash_bytes(password)
end, function(password, hash)
    password = native_string(password)
    if password == nil then
        fail("native 000000002e310acd: Argument at index 0 was null.", 0)
    end
    hash = native_string(hash)
    if hash == nil then
        fail("native 000000002e310acd: Argument at index 1 was null.", 0)
    end
    local verified, message = verify_bytes(password, hash)
    if message ~= nil then fail("native 000000002e310acd: " .. message, 0) end
    return verified
end
"#;

pub(super) fn register(lua: &Lua, globals: &Table) -> mlua::Result<()> {
    let hash_bytes = lua.create_function(|_, password: LuaString| {
        crate::watchdog::work("GetPasswordHash", || hash_password(&password.as_bytes()))
            .map_err(mlua::Error::external)
    })?;
    let verify_bytes = lua.create_function(|lua, (password, hash): (LuaString, LuaString)| {
        match crate::watchdog::work("VerifyPasswordHash", || {
            verify_password(&password.as_bytes(), &hash.as_bytes())
        }) {
            Ok(true) => Ok((Value::Integer(1), None)),
            Ok(false) => Ok((Value::Boolean(false), None)),
            Err(message) => Ok((Value::Boolean(false), Some(lua.create_string(message)?))),
        }
    })?;
    let (get_hash, verify_hash) = crate::scripting::builtin::load!(
        lua,
        "Password natives",
        PASSWORD_WRAPPERS
    )?
    .call::<(Function, Function)>((hash_bytes, verify_bytes, string_argument(lua)?))?;

    globals.raw_set("GetPasswordHash", get_hash)?;
    globals.raw_set("VerifyPasswordHash", verify_hash)
}

fn bcrypt_password(value: &[u8]) -> &[u8] {
    let value = c_string(value);
    &value[..value.len().min(BCRYPT_PASSWORD_BYTES)]
}

pub(in crate::scripting) fn hash_password(password: &[u8]) -> bcrypt::BcryptResult<String> {
    Ok(hash_with_result(bcrypt_password(password), BCRYPT_COST)?.format_for_version(Version::TwoA))
}

pub(in crate::scripting) fn verify_password(password: &[u8], hash: &[u8]) -> Result<bool, Vec<u8>> {
    let password = bcrypt_password(password);
    let hash = c_string(hash);
    if hash.len() != 60
        || !matches!(
            &hash[..7],
            [b'$', b'2', b'a' | b'b' | b'y', b'$', _, _, b'$']
        )
    {
        return Ok(false);
    }
    let mut cost = 0;
    for &digit in &hash[4..6] {
        if !digit.is_ascii_digit() {
            return Err([b"String contains non-digit char: ".as_slice(), &[digit]].concat());
        }
        cost = 10 * cost + (digit - b'0');
    }
    if hash[7..29]
        .iter()
        .any(|byte| !byte.is_ascii_alphanumeric() && !matches!(byte, b'.' | b'/'))
    {
        return Err(b"base64_decode: invalid base64 character '\x80'".to_vec());
    }
    if !(4..=18).contains(&cost) {
        return Err(STOCK_COST_ERROR.to_vec());
    }
    Ok(std::str::from_utf8(hash).is_ok_and(|hash| bcrypt::verify(password, hash).unwrap_or(false)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_and_verifies_with_stock_bcrypt_contract() -> mlua::Result<()> {
        let lua = Lua::new();
        register(&lua, &lua.globals())?;
        lua.load(
            r##"
local secret = "synthetic-password"
local hash = GetPasswordHash(secret)
assert(type(hash) == "string" and #hash == 60, "shape")
assert(hash:match("^%$2a%$11%$") ~= nil, hash)
assert(select("#", GetPasswordHash(secret)) == 1, "count")
assert(VerifyPasswordHash(secret, hash) == 1, "true result")
assert(math.type(VerifyPasswordHash(secret, hash)) == "integer", "true type")
assert(VerifyPasswordHash("another-synthetic-password", hash) == false, "false result")
assert(type(VerifyPasswordHash("another-synthetic-password", hash)) == "boolean", "false type")
assert(VerifyPasswordHash(secret, "malformed") == false, "malformed")
assert(VerifyPasswordHash("synthetic-password\0ignored", hash) == 1, "nul")
assert(VerifyPasswordHash(string.rep("x", 75), GetPasswordHash(string.rep("x", 72) .. "tail")) == 1, "truncation")
assert(VerifyPasswordHash("synthetic-password", "$2a$11$......................Pv9IKrBd2dA7nt87xgafYHXlrDYFD9C") == 1, "fixed vector")
"##,
        )
        .exec()
    }

    #[test]
    fn reports_null_arguments_using_stock_native_errors() -> mlua::Result<()> {
        let lua = Lua::new();
        register(&lua, &lua.globals())?;
        lua.load(
            r#"
local function fails_with(call, expected)
    local ok, message = pcall(call)
    assert(not ok and message == expected, tostring(message))
end

fails_with(function() GetPasswordHash() end, "native 0000000023473ea4: Argument at index 0 was null.")
fails_with(function() GetPasswordHash(false) end, "native 0000000023473ea4: Argument at index 0 was null.")
fails_with(function() GetPasswordHash(0) end, "native 0000000023473ea4: Argument at index 0 was null.")
fails_with(function() VerifyPasswordHash() end, "native 000000002e310acd: Argument at index 0 was null.")
fails_with(function() VerifyPasswordHash("synthetic") end, "native 000000002e310acd: Argument at index 1 was null.")
fails_with(function() VerifyPasswordHash(false, "hash") end, "native 000000002e310acd: Argument at index 0 was null.")
fails_with(function() VerifyPasswordHash("synthetic", 0) end, "native 000000002e310acd: Argument at index 1 was null.")
"#,
        )
        .exec()
    }

    #[test]
    fn uses_stock_bcrypt_versions_and_format_errors() -> mlua::Result<()> {
        let lua = Lua::new();
        register(&lua, &lua.globals())?;
        lua.load(
            r#"
local hash = '$2a$11$......................Pv9IKrBd2dA7nt87xgafYHXlrDYFD9C'
local function verify(digest)
    return VerifyPasswordHash('synthetic-password', digest)
end
assert(verify('$2b' .. hash:sub(4)) == 1)
assert(verify('$2y' .. hash:sub(4)) == 1)
assert(verify('$2x' .. hash:sub(4)) == false)
assert(verify(hash:sub(1, 59) .. '?') == false)

local function rejects(digest, expected)
    local ok, message = pcall(verify, digest)
    assert(not ok and message:find(expected, 1, true), tostring(message))
end
rejects('$2a$03' .. hash:sub(7), 'Invalid bcrypt work factor in make_bcrypt:')
rejects('$2a$19' .. hash:sub(7), 'Invalid bcrypt work factor in make_bcrypt:')
rejects('$2a$ab' .. hash:sub(7), 'String contains non-digit char: a')
rejects(hash:sub(1, 7) .. '?' .. hash:sub(9), "base64_decode: invalid base64 character '\128'")
"#,
        )
        .exec()
    }
}
