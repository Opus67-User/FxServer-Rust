local function repr(value)
    if type(value) == "number" then
        local state = value ~= value and "nan" or value == math.huge and "positive" or
            value == -math.huge and "negative" or tostring(value)
        return math.type(value) .. ":" .. state
    end
    if type(value) == "string" then
        return "string:" .. value:gsub(".", function(b) return ("%02x"):format(b:byte()) end)
    end
    return type(value) .. ":" .. (type(value) == "table" and "-" or tostring(value))
end

local function record(case, input, start, null, inspect)
    local result = table.pack(json.decode(input, start, null))
    local parts = {case, result.n, repr(result[1]), repr(result[2]), repr(result[3])}
    if type(result[1]) == "table" and inspect then
        local values = table.pack(inspect(result[1]))
        for i = 1, values.n do
            parts[#parts + 1] = repr(values[i])
        end
    end
    print("JSON-NONFINITE|" .. table.concat(parts, "|"))
end

local function first(t) return t[1] end
record("array", "[NaN,Infinity,-Infinity]", nil, nil, function(t) return t[1],t[2],t[3] end)
record("object", '{"n":NaN,"p":Infinity,"m":-Infinity}', nil, nil, function(t) return t.n,t.p,t.m end)
record("nested", '{"a":[{"b":-Infinity},NaN,Infinity]}', nil, nil,
    function(t) return t.a[1].b,t.a[2],t.a[3] end)
record("short_inf", "[Inf,-Inf]", nil, nil, function(t) return t[1],t[2] end)
record("signed_nan", "[-NaN]", nil, nil, first)
record("offset", "xx[NaN,Infinity]  ", 3, nil, function(t) return t[1],t[2] end)
record("nul", "[NaN]\0garbage", nil, nil, first)
record("strings_and_null", '["NaN","Infinity","-Infinity",null,NaN]', nil, false,
    function(t) return t[1],t[2],t[3],t[4],t[5] end)
record("duplicate", '{"x":NaN,"x":Infinity}', nil, nil, function(t) return t.x end)
record("trailing_comma", '[NaN,{"n":Infinity,},]', nil, nil, function(t) return t[1],t[2].n end)
record("bad_nan", "[Na]", nil, nil)
record("bad_suffix", "[NaNx]", nil, nil)
record("bad_infinity", '["x",Infinit]', nil, nil)
record("bad_separator", "[Infinity -Infinity]", nil, nil)
record("bad_key", "{NaN:1}", nil, nil)
record("missing_close", '{"x":-Infinity', nil, nil)
print("JSON-NONFINITE|complete")
