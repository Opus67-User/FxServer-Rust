local function repr(value)
    local kind = math.type(value) or type(value)
    if kind == "string" then
        return "string:" .. value:gsub(".", function(b) return ("%02x"):format(b:byte()) end)
    elseif kind == "float" then
        return "float:" .. string.pack(">d", value):gsub(".", function(b) return ("%02x"):format(b:byte()) end)
    end
    return kind .. ":" .. (kind == "table" and "-" or tostring(value))
end
local function record(case, ...)
    local result = table.pack(...)
    local fields = {case, tostring(result.n)}
    for i = 1, result.n do fields[#fields + 1] = repr(result[i]) end
    print("JSON-PRESET|" .. table.concat(fields, "|"))
end
local function decode(case, source, start, key)
    local value, position, error = json.decode(source, start)
    if error ~= nil then
        record(case, value, position, error)
    elseif type(value) == "table" then
        record(case, value, position, value[key])
    else
        record(case, value, position)
    end
end
record("initial", json.getoption and "available" or "missing")
if json.getoption then
    local get = function() return json.getoption("decoder_preset") end
    local valid, preset = true
    if type(pcall) == "function" then
        valid, preset = pcall(get)
    else
        valid, preset = true, get()
    end
    if valid then
        record("default_get", preset)
        decode("default_object", '{"x":2}', nil, "x")
        decode("default_block", '/* note */ [1]', nil, 1)
        decode("default_line", '[1,// note\n2]', nil, 2)
        decode("default_trailing", '[2,]', nil, 1)
        decode("default_inf", 'Infinity')
        decode("default_precision", '0.12345678901234567')
        record("set_extended", json.setoption("decoder_preset", "extended"))
        record("extended_get", get())
        decode("extended_block", '/* note */ [1]', nil, 1)
        decode("extended_line", '[1,// note\n2]', nil, 2)
        decode("extended_trailing", '[2, /* note */]', nil, 1)
        decode("extended_literal", '["/* text */ // text"]', nil, 1)
        decode("extended_offset", 'xx/* note */ [2]  ', 3, 1)
        decode("extended_after_root", '2// note')
        decode("extended_inf", '/* note */ Infinity')
        decode("extended_precision", '0.12345678901234567')
        decode("extended_bad_comment", '[1,/* note')
        decode("extended_invalid_separator", '[1/* note */ 2]', nil, 1)
        record("set_default", json.setoption("decoder_preset", "default"))
        record("reset_get", get())
        decode("reset_rejects_comments", '/* note */ [1]', nil, 1)
    end
end
print("JSON-PRESET|complete")
