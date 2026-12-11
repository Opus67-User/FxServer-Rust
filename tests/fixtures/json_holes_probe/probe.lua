local option = "with_hole"

local function record(case, ...)
    local result = table.pack(...)
    local fields = {case, tostring(result.n)}
    for i = 1, result.n do
        fields[#fields + 1] = type(result[i]) .. ":" .. tostring(result[i])
    end
    print("JSON-HOLES|" .. table.concat(fields, "|"))
end

local function encode_cases(case, options)
    record(case .. "_dense", json.encode({1, 2, 3}, options))
    record(case .. "_leading", json.encode({[3] = 3}, options))
    local interior = json.encode({1, [3] = 3}, options)
    local decoded = json.decode(interior, 1, json.null)
    record(case .. "_interior", interior:sub(1, 1),
        decoded[1] or decoded["1"],
        decoded[2] == json.null,
        decoded[3] or decoded["3"])
    record(case .. "_nested", json.encode({items = {[2] = "second"}}, options))
end

encode_cases("default")
encode_cases("call_false", {[option] = false})
record("default_option", json.getoption(option))
record("set_false", json.setoption(option, false))
record("false_option", json.getoption(option))
encode_cases("module_false")
encode_cases("call_true", {[option] = true})
record("false_after_call", json.getoption(option))
record("set_true", json.setoption(option, true))
record("true_option", json.getoption(option))
record("true_after_call", json.encode({[2] = 2}, {[option] = false}), json.getoption(option))
record("below_cutoff", json.encode({[10] = 10}))
record("at_cutoff", json.encode({[11] = 11}))
local thin = json.encode({1, 2, 3, [11] = 11})
local thin_values = json.decode(thin)
record("below_density", thin:sub(1, 1), thin_values["11"])
record("at_density", json.encode({1, 2, 3, 4, [11] = 11}))
record("dense_tagged", json.encode(json.array({1, 2, 3}), {[option] = false}))
record("sparse_tagged", json.encode(json.array({[2] = 2}), {[option] = false}))
print("JSON-HOLES|complete")
