local option = "empty_table_as_array"

local function record(case, ...)
    local result = table.pack(...)
    local fields = {case, tostring(result.n)}
    for i = 1, result.n do
        fields[#fields + 1] = type(result[i]) .. ":" .. tostring(result[i])
    end
    print("JSON-EMPTY|" .. table.concat(fields, "|"))
end

local function encode_shapes(case, options)
    record(case .. "_root",
        json.encode({}, options),
        json.encode(json.array(), options),
        json.encode(json.object(), options))
    record(case .. "_nested",
        json.encode({{}, json.array(), json.object()}, options),
        json.encode({inner = {}}, options),
        json.encode({inner = json.array()}, options),
        json.encode({inner = json.object()}, options))
end

encode_shapes("default")
encode_shapes("call_false", {[option] = false})
record("default_option", json.getoption(option))
record("set_false", json.setoption(option, false))
record("false_option", json.getoption(option))
encode_shapes("module_false")
encode_shapes("call_true", {[option] = true})
record("false_after_call", json.getoption(option))
record("decoded_tags", json.encode({json.decode("[]"), (json.decode("{}"))}))
record("untagged_meta", json.encode(setmetatable({}, {})))
record("nonempty_shapes", json.encode({{1}, {item = 1}}))
record("set_true", json.setoption(option, true))
record("true_option", json.getoption(option))
encode_shapes("module_true")
record("true_after_call", json.encode({}, {[option] = false}), json.getoption(option), json.encode({}))
print("JSON-EMPTY|complete")
