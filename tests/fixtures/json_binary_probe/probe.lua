local function repr(value)
    local kind = math.type(value) or type(value)
    if kind == "string" then
        local hex = value:gsub(".", function(b) return ("%02x"):format(b:byte()) end)
        return ("string:%d:%s"):format(#value, hex)
    end
    return kind .. ":" .. (kind == "table" and "-" or tostring(value))
end

local function record(case, input, start, inspect)
    local values = table.pack(json.decode(input, start))
    local fields = {case, tostring(values.n)}
    for i = 1, values.n do
        fields[#fields + 1] = repr(values[i])
    end
    if inspect and type(values[1]) == "table" then
        fields[#fields + 1] = repr(inspect(values[1]))
    end
    print("JSON-BINARY|" .. table.concat(fields, "|"))
end

local ff = string.char(255)
record("utf8", '"' .. string.char(195,169,240,159,153,130) .. '"')
record("invalid_lead", '"a' .. ff .. 'b"')
record("invalid_continuation", '"' .. string.char(195,40) .. '"')
record("orphan_continuation", '"' .. string.char(128) .. '"')
record("nested", '["' .. ff .. '",NaN,]', nil, function(t) return t[1] end)
record("binary_key", '{"' .. ff .. '":"x"}', nil, function(t) return t[ff] end)
record("offset", 'xx"' .. ff .. '"', 3)
record("escaped_nul", [["a\u0000b"]])
record("literal_nul", '"a\0b"')
record("terminating_nul", '"ok"\0' .. ff)
record("raw_control", '"a' .. string.char(1) .. 'b"')
record("surrogate_pair", [["\ud83d\ude42"]])
record("high_surrogate", [["\ud800"]])
record("low_surrogate", [["\udc00"]])
record("bad_hex", [["\u00x1"]])
record("invalid_outside", '[' .. ff .. ']')
print("JSON-BINARY|complete")
