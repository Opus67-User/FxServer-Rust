local function repr(value)
    if type(value) == "string" then
        return "string:" .. value:gsub(".", function(b) return ("%02x"):format(b:byte()) end)
    end
    return type(value) .. ":" .. tostring(value)
end
local function record(case, ...)
    local result = table.pack(...)
    local fields = {case, tostring(result.n)}
    for i = 1, result.n do fields[#fields + 1] = repr(result[i]) end
    print("JSON-OPTIONS|" .. table.concat(fields, "|"))
end
record("exports", type(json.getoption), type(json.setoption))
if type(json.setoption) == "function" and type(json.getoption) == "function" then
    record("layout_defaults", json.getoption("pretty"), json.getoption("indent"), json.getoption("single_line"))
    record("other_defaults", json.getoption("sort_keys"), json.getoption("vectorarray"), json.getoption("null"))
    record("setter_count", json.setoption("indent", true))
    record("layout_alias", json.getoption("pretty"), json.getoption("indent"))
    record("layout_inherited", json.encode({1, 2}))
    record("layout_override", json.encode({1, 2}, {pretty = false}))
    json.setoption("single_line", true)
    record("inline_inherited", json.encode({1, 2}))
    record("inline_override", json.encode({1, 2}, {single_line = false}))
    json.setoption("pretty", false)
    json.setoption("sort_keys", true)
    local mixed = {[2] = 9, a = 1}
    record("sort_inherited", json.encode(mixed))
    record("sort_override", json.decode(json.encode(mixed, {sort_keys = false}))["2"])
    json.setoption("vectorarray", true)
    record("vector_inherited", json.encode(vector2(1, 2)))
    record("vector_override", json.encode(vector2(1, 2), {vectorarray = false}))
    record("after_overrides", json.getoption("sort_keys"), json.getoption("vectorarray"), json.getoption("single_line"))
    json.setoption("null", false)
    local value, position = json.decode('{"v":null}')
    record("null_inherited", type(value.v), value.v == json.null, position)
    local explicit, nextpos = json.decode('{"v":null}', 1, false)
    record("null_override", explicit.v, nextpos, json.getoption("null"))
    record("null_explicit_nil", json.decode("null", 1, nil))
    json.setoption("null", true)
    record("null_reset", json.decode("null"))
end
print("JSON-OPTIONS|complete")
