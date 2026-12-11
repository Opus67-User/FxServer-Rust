JsonProbeRecords = {}

local function record(case, ...)
    local values = table.pack(...)
    local tokens = {}
    for index = 1, values.n do
        local value = values[index]
        local kind = math.type(value) or type(value)
        local text = tostring(value)
        if kind == "string" then
            text = "0x" .. value:gsub(".", function(byte)
                return ("%02x"):format(byte:byte())
            end)
        end
        tokens[index] = kind .. "=" .. text
    end
    local line = ("[cfxlua-json] %s %d %s"):format(case, values.n, table.concat(tokens, " "))
    JsonProbeRecords[#JsonProbeRecords + 1] = line
    print(line)
end

record("empty_array", json.encode({}))
record("empty_object", json.encode(json.object()))
record("array", json.encode({false, 0, "text"}))
record("sparse_array", json.encode({[3] = 3}))
record("mixed_object", json.encode({[2] = 9, a = 1}, {sort_keys = true}))
record("nested", json.encode({b = {1, false}, a = json.object()}, {sort_keys = true}))
record("numbers", json.encode(1.0), json.encode(-5), json.encode(math.huge))
record("escaped", json.encode("a\0\31\n\"\\b"))
record("invalid_utf8", json.encode("\255"))
record("null_sentinel", json.null() == json.null, json.encode(json.null))
record("tagged_array", json.isarray(json.array()), json.isarray({1}))
record("tagged_object", json.isobject(setmetatable({}, {__jsontype = "object"})))
record("object_tag_on_array", json.encode(json.object({1})))
record("decode_positions", json.decode("  123  "))
record("offset", json.decode("xx123", 3))
record("coerced_input", json.decode(123))
record("embedded_nul", json.decode("123\0xxx"))
record("decode_null", json.decode("null"))
record("replacement_null", json.decode("null", 1, false))
record("replacement_sentinel", json.decode("null", 1, json.null) == json.null)
record("nested_null", json.decode('{"x":[null]}', 1, false).x[1])
record("parsed_types", json.isarray(json.decode("[]")), json.isobject(json.decode("{}")))
record("explicit_metatable", getmetatable((json.decode("{}", 1, nil, {marker = 5}))).marker)
record("duplicate_key", json.decode('{"a":1,"a":2}').a)
record("decode_nul_string", json.decode([["a\u0000b"]]))
record("invalid_empty", json.decode(""))
record("invalid_missing_key", json.decode("{"))
record("invalid_trailing", json.decode("34 garbage"))
local layout = {a = {1, 2}, b = {json.object(), {false}}}
record("pretty_nested", json.encode(layout, {indent = true, sort_keys = true}))
record("pretty_option", json.encode(layout, {pretty = true, sort_keys = true}))
record("pretty_empty_array", json.encode({}, {indent = true}))
record("pretty_empty_object", json.encode(json.object(), {indent = true}))
record("pretty_disabled", json.encode(layout, {indent = false, sort_keys = true}))
record("pretty_scalar", json.encode("a\nb", {indent = true}))
record("pretty_string_indent", json.encode({1, 2}, {indent = "  "}))
record("pretty_single_line", json.encode({1, 2}, {indent = true, single_line = true}))
record("single_line_only", json.encode({1, 2}, {single_line = true}))
record("single_line_nested", json.encode(layout, {pretty = true, single_line = true, sort_keys = true}))
record("pretty_false_indent_true", json.encode({1, 2}, {pretty = false, indent = true}))
record("pretty_true_indent_false", json.encode({1, 2}, {pretty = true, indent = false}))
print("[cfxlua-json] complete")
