local record = NativeParityResult

local build = record("runtime.game_build", GetGameBuildNumber())
assert(math.type(build) == "integer" and build == 0)
assert(record("runtime.game_build_count", select("#", GetGameBuildNumber("ignored"))) == 1)

local fallback = 9.25
assert(record("convar.float_decimal", GetConvarFloat("parity_decimal", fallback)) == -12.5)
assert(record("convar.float_hex", GetConvarFloat("parity_hex", fallback)) == 6)
assert(record("convar.float_hex_invalid", GetConvarFloat("parity_hex_invalid", fallback)) == 0)
local negative_zero = record("convar.float_hex_negative_zero", GetConvarFloat("parity_hex_negative_zero", fallback))
assert(negative_zero == 0 and 1 / negative_zero == -math.huge)
assert(record("convar.float_hex_above_midpoint", GetConvarFloat("parity_hex_above_midpoint", fallback)) == 1 + 2 ^ -23)
assert(record("convar.float_hex_below_midpoint", GetConvarFloat("parity_hex_below_midpoint", fallback)) == 1 + 2 ^ -23)
assert(record("convar.float_underflow", GetConvarFloat("parity_underflow", fallback)) == fallback)
assert(record("convar.float_subnormal", GetConvarFloat("parity_subnormal", fallback)) == 9.80908925027372e-45)
assert(record("convar.float_overflow", GetConvarFloat("parity_overflow", fallback)) == fallback)
local nan = record("convar.float_nan", GetConvarFloat("parity_nan", fallback))
assert(nan ~= nan)
assert(record("convar.float_infinity", GetConvarFloat("parity_infinity", fallback)) == -math.huge)
assert(record("convar.float_omitted", GetConvarFloat("parity_missing")) == 0)
assert(record("convar.float_integer_default", GetConvarFloat("parity_missing", 1)) == 2 ^ -149)

print("[native-parity] passed GetGameBuildNumber, GetConvarFloat")
