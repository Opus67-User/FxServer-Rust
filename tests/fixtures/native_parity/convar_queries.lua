local key = "FXSERVER_RUST_PARITY_VALUE"
assert(GetConvar(key, "") == "-17suffix", "GetConvar case-insensitive lookup")
assert(GetConvarInt(key, 0) == -17, "GetConvarInt signed decimal prefix")
assert(GetConvarBool(key, false) == 1, "GetConvarBool nonzero result")

local missing = "fxserver_rust_parity_missing"
assert(GetConvar(missing, "fallback") == "fallback", "GetConvar string default")
assert(GetConvar(missing) == nil, "GetConvar omitted default")
assert(GetConvarInt(missing, -42) == -42, "GetConvarInt integer default")
assert(GetConvarBool(missing, false) == false, "GetConvarBool false default")
assert(GetConvarBool(missing, true) == 1, "GetConvarBool true default")

print("[native-parity] passed GetConvar, GetConvarInt, GetConvarBool")
