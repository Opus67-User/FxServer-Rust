local invoke = Citizen.InvokeNative
local integer = Citizen.ResultAsInteger()
local long = Citizen.ResultAsLong()
local float = Citizen.ResultAsFloat()
local string_result = Citizen.ResultAsString()
local anyway = Citizen.ReturnResultAnyway()

local function check(case, expected_type, expected, ...)
    local result = table.pack(invoke(...))
    local value = result[1]
    local actual_type = math.type(value) or type(value)
    assert(result.n == 1 and actual_type == expected_type and value == expected, case)
    print("HASH-PROBE|" .. case .. "|" .. actual_type .. "=" .. tostring(value))
end

check("build-default", "boolean", false, 0x804B9F7B)
check("build-int", "integer", 0, "0x804B9F7B", integer)
check("build-long", "integer", 0, 0x804B9F7B, long)
check("build-float", "float", 0.0, 0x804B9F7B, float)
check("build-anyway", "boolean", false, 0x804B9F7B, anyway)
check("build-last-meta", "integer", 0, 0x804B9F7B, float, integer, anyway)
check("dup-default", "integer", 1, 0xCF24C52E)
check("dup-int", "integer", 1, 0xCF24C52E, integer)
check("dup-as-float", "float", 2 ^ -149, 0xCF24C52E, float)
check("game-string", "string", "fxserver", 0xE8EAA18B, string_result)
check("game-default", "integer", 2146290430, 0xE8EAA18B)
check("game-as-long", "integer", -2401053090465854722, 0xE8EAA18B, long)
check("name", "string", "hash_probe", 0xE5E9EBBB, string_result)
check("state", "string", "starting", 0x4039B485, "hash_probe", string_result)
check("state-missing", "string", "missing", 0x4039B485, "absent_probe", string_result)
check("by-index-missing", "nil", nil, 0x387246B7, -1, string_result)
check("by-index-default", "boolean", false, 0x387246B7, -1)
local count = invoke(0x0863F27B, integer)
assert(math.type(count) == "integer" and count > 0 and count == GetNumResources())
print("HASH-PROBE|resource-count|boolean=true")
local timer = invoke(0xA4EA0691, long)
assert(math.type(timer) == "integer" and timer >= 0 and GetGameTimer() >= timer)
print("HASH-PROBE|timer|boolean=true")
local instance_hash = 0x9F1C4383
local instance = GetInstanceId()

local function check_instance(case, expected_type, expected, ...)
    local result = table.pack(invoke(...))
    local value = result[1]
    assert(result.n == 1 and (math.type(value) or type(value)) == expected_type and value == expected, case)
    print("HASH-PROBE|instance-" .. case .. "|boolean=true")
end

assert(math.type(instance) == "integer" and instance >= 0 and instance <= 32767)
local implicit_instance = instance ~= 0 and instance or false
check_instance("default", type(implicit_instance) == "number" and "integer" or "boolean",
    implicit_instance, instance_hash)
check_instance("integer", "integer", instance, instance_hash, integer)
check_instance("long", "integer", instance, instance_hash, long)
check_instance("float", "float", instance * (2 ^ -149), instance_hash, float)
check_instance("extra-argument", "integer", instance, instance_hash, 123, integer)
check_instance("string-hash", "integer", instance, "0x9F1C4383", integer)
check_instance("last-marker", "integer", instance, instance_hash, float, integer)
check_instance("repeat", "integer", instance, instance_hash, integer)
check("hash-int", "integer", -1216765807, 0x98EFF6F1, "AdDeR", integer)
check("hash-long", "integer", 3078201489, 0x98EFF6F1, "AdDeR", long)
check("hash-nul", "integer", -1216765807, 0x98EFF6F1, "adder\0ignored", integer)
check("hash-table-arg", "integer", -1216765807, 0x98EFF6F1, {__data = "adder"}, integer)
local model = setmetatable({}, {__data = function() return "adder" end, __metatable = false})
check("hash-data-metamethod", "integer", -1216765807, 0x98EFF6F1, model, integer)
check("convar-string", "string", "-17suffix", 0x6CCD2564, "mixed", "fallback", string_result)
check("convar-missing-fallback", "string", "fallback", 0x6CCD2564, "absent_probe", "fallback", string_result)
check("convar-optional-default", "nil", nil, 0x6CCD2564, "absent_probe", string_result)
check("convar-int", "integer", -17, 0x935C0AB2, "mixed", 0, integer)
check("implicit-int-negative", "integer", -17, 0x935C0AB2, "mixed", 0)
check("implicit-int-zero", "boolean", false, 0x935C0AB2, "absent_probe", 0)
check("implicit-int-sign-bit", "integer", -2147483648, 0x935C0AB2, "absent_probe", 0x80000000)
check("implicit-int-truncate", "integer", 5, 0x935C0AB2, "absent_probe", 0x100000005)
check("implicit-int-bool-default", "integer", 1, 0x935C0AB2, "absent_probe", true)
check("implicit-bool-false", "boolean", false, 0x7E8EBFE5, "absent_probe", false)
check("implicit-float-zero", "boolean", false, 0x009E666D, "absent_probe", 0)
check("implicit-float-negative-zero", "integer", -2147483648, 0x009E666D, "absent_probe", 0x80000000)
check("implicit-string-result", "integer", 2146290430, 0x4039B485, "hash_probe")
check("implicit-stored-string", "integer", 2146290430, 0x6CCD2564, "mixed", "fallback")
check("implicit-fallback-string", "integer", 2146290430, 0x6CCD2564, "absent_probe", "fallback")
check("implicit-string-missing", "boolean", false, 0x61DCF017, "absent_probe")
check("implicit-table-hash", "integer", -1216765807, 0x98EFF6F1, model)
check("implicit-extra-arg", "integer", -17, 0x935C0AB2, "mixed", 0, 1)
check("implicit-moved-marker", "integer", 0, 0x935C0AB2, integer, "absent_probe", 0)
check("convar-int-long", "integer", 4294967279, 0x935C0AB2, "mixed", 0, long)
check("convar-int-string-slot", "integer", 2146290430, 0x935C0AB2, "absent_probe", "42", integer)
check("convar-float", "float", 1.25, 0x009E666D, "decimal", 0, float)
check("convar-float-default-result", "integer", 1067450368, 0x009E666D, "decimal", 0)

local convar_float_hash = 0x009E666D
local convar_float_name = "hash_probe_float"
local function check_float_bits(case, expected, ...)
    local result = table.pack(invoke(...))
    assert(result.n == 1 and math.type(result[1]) == "float", case)
    local bits = string.unpack("<I8", string.pack("<d", result[1]))
    assert(bits == expected, ("%s: expected %016x, got %016x"):format(case, expected, bits))
    print(("HASH-PROBE|%s|float-bits=%016x"):format(case, bits))
end

for _, case in ipairs({
    {"signaling", "nan(snan)", 0x7F800001, 0x7F800001, 0x7FF8000020000000},
    {"negative-signaling", "-nan(snan)", 0xFF800001 - 0x100000000, 0xFF800001, 0xFFF8000020000000},
}) do
    local name, input, signed, word, number_bits = table.unpack(case)
    local prefix = "convar-float-" .. name
    SetConvar(convar_float_name, input)
    check(prefix .. "-implicit", "integer", signed, convar_float_hash, convar_float_name, 0)
    check(prefix .. "-integer", "integer", signed, convar_float_hash, convar_float_name, 0, integer)
    check(prefix .. "-long", "integer", word, convar_float_hash, convar_float_name, 0, long)
    check_float_bits(prefix .. "-float", number_bits, convar_float_hash, convar_float_name, 0, float)
end

SetConvar(convar_float_name, "nan(snan)")
check("convar-float-string-hash", "integer", 0x7F800001, "0x009E666D", convar_float_name, 0)
check("convar-float-extra-argument", "integer", 0x7F800001, convar_float_hash, convar_float_name, 0, 123, integer)
check("convar-float-moved-markers", "integer", 0x7F800001, convar_float_hash, float, convar_float_name, 0, integer, anyway)
check_float_bits("convar-float-numeric-default", 0x7FF8000020000000, convar_float_hash, convar_float_name, 9.25, float)
check("convar-float-signaling-default", "integer", 0x7F800001, convar_float_hash, "absent_probe", 0x7F800001)
check("convar-float-signaling-table-default", "integer", 0xFF800001, convar_float_hash,
    "absent_probe", {__data = 0xFF800001}, long)
check("convar-float-finite-default", "float", 9.25, convar_float_hash, "absent_probe", 9.25, float)
check_float_bits("convar-float-negative-zero", 0x8000000000000000, convar_float_hash, "absent_probe", 0x80000000, float)

check("convar-bool-slot", "integer", 1, 0x7E8EBFE5, "absent_probe", 257, integer)
check("unknown", "boolean", false, 0x12345678)
check("hash-invalid", "boolean", false, "invalid")
check("unknown-int", "integer", 0, 0x12345678, integer)
check("unknown-long", "integer", 0, 0x12345678, long)
check("unknown-float", "float", 0.0, 0x12345678, float)
check("unknown-string", "nil", nil, 0x12345678, string_result)

local named = GetHashKey
GetHashKey = function() return -1 end
check("native-registry", "integer", -1216765807, 0x98EFF6F1, "adder", integer)
GetHashKey = named

local string_metatable = getmetatable("")
local original_tostring = string_metatable.__tostring
local tostring_calls = 0
string_metatable.__tostring = function(text)
    tostring_calls = tostring_calls + 1
    if text == "adder" then return "sultan" end
    if text == "mixed" then return "missing_probe" end
    if text == "hash_probe" then return "missing_probe" end
    return text
end
local named_hash = GetHashKey("adder")
local named_convar = GetConvar("mixed", "fallback")
local named_state = GetResourceState("hash_probe")
local named_calls = tostring_calls
tostring_calls = 0
local raw_hash = invoke(0x98EFF6F1, "adder", integer)
local implicit_hash = invoke(0x98EFF6F1, "adder")
local raw_convar = invoke(0x6CCD2564, "mixed", "fallback", string_result)
local raw_state = invoke(0x4039B485, "hash_probe", string_result)
string_metatable.__tostring = original_tostring
assert(named_hash == GetHashKey("sultan") and named_convar == "fallback" and named_state == "missing")
assert(named_calls > 0 and tostring_calls == 0)
assert(raw_hash == -1216765807 and implicit_hash == raw_hash and raw_convar == "-17suffix" and raw_state == "starting")
print("HASH-PROBE|direct-string-metamethod|boolean=true")

hash_dispatch_passed = true
print("HASH_PROBE_DONE")
