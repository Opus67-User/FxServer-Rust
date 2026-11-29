local record = NativeParityResult
local key = "FXSERVER_RUST_PARITY_VALUE"
assert(record("convar.string", GetConvar(key, "")) == "-17suffix", "GetConvar case-insensitive lookup")
assert(record("convar.integer", GetConvarInt(key, 0)) == -17, "GetConvarInt signed decimal prefix")
assert(record("convar.boolean_nonzero", GetConvarBool(key, false)) == 1, "GetConvarBool nonzero result")

local missing = "fxserver_rust_parity_missing"
assert(record("convar.string_default", GetConvar(missing, "fallback")) == "fallback", "GetConvar string default")
assert(record("convar.omitted_default", GetConvar(missing)) == nil, "GetConvar omitted default")
assert(record("convar.integer_default", GetConvarInt(missing, -42)) == -42, "GetConvarInt integer default")
assert(record("convar.false_default", GetConvarBool(missing, false)) == false, "GetConvarBool false default")
assert(record("convar.true_default", GetConvarBool(missing, true)) == 1, "GetConvarBool true default")

print("[native-parity] passed GetConvar, GetConvarInt, GetConvarBool")
