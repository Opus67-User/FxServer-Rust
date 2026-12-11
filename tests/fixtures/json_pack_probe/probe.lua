local function repr(value)
    if value == json.null then return "json.null" end
    return type(value) .. ":" .. tostring(value)
end

local function record(case, ...)
    local result = table.pack(...)
    local fields = {case, tostring(result.n)}
    for i = 1, result.n do fields[#fields + 1] = repr(result[i]) end
    print("JSON-PACK|" .. table.concat(fields, "|"))
end

local function encode(case, data, options)
    local output = table.pack(json.encode(data, options))
    local encoded = output[1]
    if encoded:sub(1, 1) == "[" then
        record(case, output.n, encoded)
    else
        local object = json.decode(encoded, 1, json.null)
        record(case, output.n, "{", object.n, object["1"], object["2"], object["3"], object.flag)
    end
end

encode("empty", table.pack())
encode("one_nil", table.pack(nil))
encode("dense", table.pack(1, false, "x"))
encode("interior_nil", table.pack(1, nil, 3))
encode("trailing_nil", table.pack(1, nil))
encode("leading_nil", table.pack(nil, 2))
encode("manual_length", {1, n = 3})
encode("manual_short_length", {1, 2, 3, n = 1})
encode("manual_zero", {1, n = 0})
encode("manual_negative", {1, n = -1})
encode("manual_float", {1, n = 2.0})
encode("manual_fraction", {1, n = 2.5})
encode("manual_string", {1, n = "2"})
encode("mixed", {1, n = 2, flag = true})
encode("sparse_at_cutoff", table.pack(1, nil, nil, nil, nil, nil, nil, nil, nil, nil, nil))
encode("array_tag", json.array(table.pack(1, nil)))
encode("object_tag", json.object(table.pack(1, nil)))
record("nested", json.encode({items = table.pack(1, nil)}))
encode("empty_option_false", table.pack(), {empty_table_as_array = false})
encode("nil_option_false", table.pack(nil), {empty_table_as_array = false})
encode("dense_no_holes", table.pack(1, 2), {with_hole = false})
encode("interior_no_holes", table.pack(1, nil, 3), {with_hole = false})
encode("trailing_no_holes", table.pack(1, nil), {with_hole = false})
encode("all_nil_no_holes", table.pack(nil), {with_hole = false})
json.setoption("with_hole", false)
encode("module_no_holes", table.pack(1, nil))
encode("call_holes", table.pack(1, nil), {with_hole = true})
record("module_after_call", json.getoption("with_hole"))
print("JSON-PACK|complete")
