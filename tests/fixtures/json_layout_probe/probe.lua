local input = {1, 2}

local function record(case, ...)
    local value = ...
    local encoded = type(value) == "string" and value:gsub(".", function(byte)
        return ("%02x"):format(byte:byte())
    end) or tostring(value)
    print(("JSON-LAYOUT|%s|%d|%s|%s"):format(case, select("#", ...), type(value), encoded))
end

record("default", json.encode(input))
record("pretty_true", json.encode(input, {pretty = true}))
record("pretty_false", json.encode(input, {pretty = false}))
record("indent_true", json.encode(input, {indent = true}))
record("indent_false", json.encode(input, {indent = false}))
record("agree_true", json.encode(input, {pretty = true, indent = true}))
record("agree_false", json.encode(input, {pretty = false, indent = false}))
record("pretty_true_indent_false", json.encode(input, {pretty = true, indent = false}))
record("pretty_false_indent_true", json.encode(input, {pretty = false, indent = true}))
print("JSON-LAYOUT|complete")
