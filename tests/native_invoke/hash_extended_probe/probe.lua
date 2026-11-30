local invoke = Citizen.InvokeNative
local integer = Citizen.ResultAsInteger()
local float = Citizen.ResultAsFloat()
local string_result = Citizen.ResultAsString()
local resource = GetCurrentResourceName()

local function observe(case, value)
    local actual_type = math.type(value) or type(value)
    print("HASH-EXTRA|" .. case .. "|" .. actual_type .. "=" .. tostring(value))
end

local function check(case, expected, ...)
    local result = table.pack(invoke(...))
    local value = result[1]
    assert(result.n == 1 and value == expected and math.type(value) == math.type(expected),
        ("%s: expected %s, got %s (%d results)"):format(case, tostring(expected), tostring(value), result.n))
    observe(case, value)
end

check("metadata-count", 1, 0x0776E864, resource, "description", integer)
check("metadata-value", "Extended native hash probe", 0x964BAB1D, resource, "description", 0, string_result)
check("metadata-missing", nil, 0x964BAB1D, resource, "description", 1, string_result)
check("metadata-missing-count", 0, 0x0776E864, resource, "missing", integer)
check("metadata-negative-index", nil, 0x964BAB1D, resource, "description", -1, string_result)
assert(invoke(0x61DCF017, resource, string_result) == GetResourcePath(resource))
observe("resource-path", true)
check("resource-path-missing", nil, 0x61DCF017, "hash_extended_missing", string_result)

local payload = "a\0b"
check("file-save", 1, 0xA09E7E7B, resource, "hash-probe.bin", payload, #payload)
local loaded = table.pack(invoke(0x76A9EE1F, resource, "hash-probe.bin", string_result))
assert(loaded.n == 1 and loaded[1] == payload)
observe("file-load-binary", (loaded[1]:gsub(".", function(byte) return ("%02x"):format(byte:byte()) end)))
check("file-load-missing", nil, 0x76A9EE1F, resource, "missing.bin", string_result)
check("file-save-missing-resource", false, 0xA09E7E7B, "hash_extended_missing", "file.bin", payload, #payload)

check("set-convar", false, 0x341B16D2, "hash_extended_convar", "value")
check("read-convar", "value", 0x6CCD2564, "hash_extended_convar", "missing", string_result)
check("set-server-info", false, 0x9338D547, "hash_extended_info", "info")
check("read-server-info", "info", 0x6CCD2564, "hash_extended_info", "missing", string_result)
check("set-game-type", false, 0xF90B7469, "Hash Test")
check("read-game-type", "Hash Test", 0x6CCD2564, "gametype", "missing", string_result)
check("set-map-name", false, 0xB7BA82DC, "Hash Map")
check("read-map-name", "Hash Map", 0x6CCD2564, "mapname", "missing", string_result)
check("enable-enhanced-host-support", false, 0xF97B1C93, true)

check("kvp-set-string", false, 0x21C7A35B, "hash_synced_string", "one")
check("kvp-set-int", false, 0x06A2B1E8, "hash_synced_int", -17)
check("kvp-set-float", false, 0x9ADD2938, "hash_synced_float", 1.25)
check("kvp-get-string", "one", 0x5240DA5A, "hash_synced_string", string_result)
check("kvp-get-int", -17, 0x557B586A, "hash_synced_int", integer)
check("kvp-get-float", 1.25, 0x35BDCEEA, "hash_synced_float", float)
check("kvp-get-float-bits", 1067450368, 0x35BDCEEA, "hash_synced_float", integer)
check("kvp-get-int-missing", 0, 0x557B586A, "hash_missing_int", integer)
check("kvp-get-float-missing", 0.0, 0x35BDCEEA, "hash_missing_float", float)
check("kvp-set-string-no-sync", false, 0x0CF9A2FF, "hash_unsynced_string", "two")
check("kvp-set-int-no-sync", false, 0x26AEB707, "hash_unsynced_int", 23)
check("kvp-set-float-no-sync", false, 0x3517BFBE, "hash_unsynced_float", -2.5)
check("kvp-get-string-no-sync", "two", 0x5240DA5A, "hash_unsynced_string", string_result)
check("kvp-get-int-no-sync", 23, 0x557B586A, "hash_unsynced_int", integer)
check("kvp-get-float-no-sync", -2.5, 0x35BDCEEA, "hash_unsynced_float", float)
check("kvp-set-float-integer-slot", false, 0x9ADD2938, "hash_int_slot", 1)
check("kvp-get-float-integer-slot", 2 ^ -149, 0x35BDCEEA, "hash_int_slot", float)
check("kvp-set-int-float-slot", false, 0x06A2B1E8, "hash_float_slot", 1.0)
check("kvp-get-int-float-slot", 1065353216, 0x557B586A, "hash_float_slot", integer)
check("kvp-flush", false, 0xE27C97A0)

local handle = table.pack(invoke(0xDD379006, "hash_unsynced_string", integer))
assert(handle.n == 1 and math.type(handle[1]) == "integer" and handle[1] >= 0)
observe("kvp-start-find", true)
check("kvp-find", "hash_unsynced_string", 0xBD7BEBC5, handle[1], string_result)
check("kvp-find-exhausted", nil, 0xBD7BEBC5, handle[1], string_result)
check("kvp-end-find", false, 0xB3210203, handle[1])
check("kvp-delete", false, 0x7389B5DF, "hash_synced_string")
check("kvp-delete-no-sync", false, 0x04152C90, "hash_unsynced_string")
check("kvp-get-deleted", nil, 0x5240DA5A, "hash_synced_string", string_result)
check("kvp-get-deleted-no-sync", nil, 0x5240DA5A, "hash_unsynced_string", string_result)

local password = "hash-probe-synthetic-password"
local digest = table.pack(invoke(0x23473EA4, password, string_result))
assert(digest.n == 1 and type(digest[1]) == "string" and #digest[1] == 60 and digest[1]:sub(1, 7) == "$2a$11$")
observe("password-hash", true)
check("password-verify", 1, 0x2E310ACD, password, digest[1])
check("password-verify-mismatch", false, 0x2E310ACD, "different-password", digest[1])

hash_extended_passed = true
print("HASH_EXTENDED_DONE")
