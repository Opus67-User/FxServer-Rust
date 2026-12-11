local function hex(s)
    return (s:gsub(".", function(c) return string.format("%02x", c:byte()) end))
end

local function bytes(s)
    local data = s:gsub("%s", "")
    return (data:gsub("..", function(pair) return string.char(tonumber(pair, 16)) end))
end

local function describe(value)
    local kind = type(value)
    if kind == "string" then return "string:" .. hex(value) end
    if kind == "number" then
        if math.type(value) == "integer" then return "integer:" .. tostring(value) end
        if value ~= value then return "float:nan" end
        return "float:" .. string.format("%a", value)
    end
    if kind == "table" then
        local fields = {}
        for key, entry in pairs(value) do
            fields[#fields + 1] = describe(key) .. "=" .. describe(entry)
        end
        table.sort(fields)
        return "table(" .. rawlen(value) .. "){" .. table.concat(fields, ",") .. "}"
    end
    if kind == "vector2" then
        return kind .. ":" .. value.x .. "," .. value.y
    end
    if kind == "vector3" then
        return kind .. ":" .. value.x .. "," .. value.y .. "," .. value.z
    end
    if kind == "vector4" or kind == "quat" then
        return kind .. ":" .. value.x .. "," .. value.y .. "," .. value.z .. "," .. value.w
    end
    return tostring(value)
end

local function probe(id, ...)
    local result = table.pack(msgpack.unpack(...))
    local fields = {}
    for i = 1, result.n do
        fields[i] = describe(result[i])
    end
    print("[msgpack-unpack] " .. id .. "=" .. result.n .. ":" .. table.concat(fields, ";"))
end

local function probe_error(id, ...)
    local ok, err = pcall(msgpack.unpack, ...)
    if ok then error(id .. " unexpectedly succeeded") end
    local message = tostring(err):match("^[^\n]*")
    print("[msgpack-unpack-error] " .. id .. "=" .. type(err) .. ":" .. message)
end

probe("empty", "")
probe("nil_results", bytes("c0 01 c0"))
probe("booleans_and_fixed_ints", bytes("c2 c3 00 7f e0 ff"))
probe("unsigned_integers", bytes("cc ff cd ffff ce ffffffff cf 7fffffffffffffff cf ffffffffffffffff"))
probe("signed_integers", bytes("d0 80 d1 8000 d2 80000000 d3 8000000000000000"))
probe("floats", bytes("ca 3fc00000 cb c002000000000000 ca 80000000 cb 7ff8000000000000"))
probe("fixed_string", bytes("a3 00ff80"))
probe("extended_strings", bytes("d9 02 00ff da 0002 00ff db 00000002 00ff"))
probe("binary_strings", bytes("c4 02 00ff c5 0002 00ff c6 00000002 00ff"))
probe("array_holes", bytes("95 01 c0 03 c0 c0"))
probe("array_lengths", bytes("dc 0001 c3 dd 00000001 c2"))
probe("map_lengths", bytes("de 0001 c3 02 df 00000001 a1 61 91 c0"))
probe("nested", bytes("81 a1 78 92 01 81 a1 79 02"))
probe("duplicate_and_nil_keys", bytes("84 c0 02 a1 61 01 a1 61 c0 a1 62 03"))
probe("numeric_map_length", bytes("83 01 0a 02 0b 03 0c"))
probe("unknown_extensions", bytes("d4 ff 00 d5 1e 00ff d6 00 00010203 c7 02 7f 00ff c8 0001 03 00 c9 00000001 03 ff"))
probe("vectors", bytes("d7 14 0000803f000000c0 c7 0c 15 0000803f000000c000004040 d8 16 0000803f000000c00000404000008040 d8 17 0000803f000000c00000404000008040"))
probe("argument_number", 100)
probe("argument_float", 0.5)
probe("start_limit_end", bytes("01 02 03"), 2, 1, 2)
probe("positive_offset", bytes("01 02 03"), 3)
probe("coerced_limit", bytes("01 02 03"), 1, "1")
probe("limit_ignores_trailing_data", bytes("01 c1"), nil, 1)
probe("zero_offset", bytes("01 02 03"), 0)
probe("empty_zero_offset", "", 0)
probe("integral_float_limit", bytes("01 02 03"), nil, 1.0)
if pcall then
    probe_error("invalid_vector", bytes("d4 14 00"))
    probe_error("missing")
    probe_error("argument_nil", nil)
    probe_error("argument_boolean", false)
    probe_error("argument_table", setmetatable({}, { __tostring = function() error("called __tostring") end }))
    probe_error("offset_at_end", bytes("01 02 03"), 4)
    probe_error("offset_past_end", bytes("01 02 03"), 5)
    probe_error("end_before_offset", bytes("01 02 03"), 3, 0, 1)
    probe_error("end_at_offset", bytes("01 02 03"), 3, 0, 2)
    probe_error("end_past_input", bytes("01 02 03"), 1, 0, 4)
    probe_error("negative_limit", bytes("01 02 03"), 1, -1)
    probe_error("noninteger_limit", bytes("01 02 03"), 1, 0.1)
    probe_error("string_offset", bytes("01 02 03"), "1")
    probe_error("negative_offset", bytes("01 02 03"), -4)
    probe_error("noninteger_offset", bytes("01 02 03"), -4.0)
    probe_error("invalid_tag", bytes("c1"))
    probe_error("invalid_trailing_tag", bytes("01 c1"))
    probe_error("incomplete_string", bytes("db 00000002 00"))
    probe_error("incomplete_array", bytes("92 01"))
    probe_error("incomplete_map", bytes("81 01"))
    probe_error("incomplete_extension", bytes("d6 00 00"))
    probe_error("incomplete_trailing_value", bytes("c3 ca 0000"))
    probe_error("nan_map_key", bytes("81 ca 7fc00000 01"))
    probe_error("bad_limit_type", bytes("01"), nil, {})
    probe_error("invalid_end_type", bytes("01"), nil, nil, 1.0)
    probe_error("negative_end", bytes("01"), nil, nil, -1)
end
print("[msgpack-unpack] complete")
