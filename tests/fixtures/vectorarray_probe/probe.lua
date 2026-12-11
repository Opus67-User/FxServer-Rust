local prefix = "VECTORARRAY|"
local function record(name, ...)
    local value = ...
    local encoded = type(value) == "string" and value:gsub(".", function(byte)
        return ("%02x"):format(byte:byte())
    end) or tostring(value)
    print(("%s%s|%d|%s|%s"):format(prefix, name, select("#", ...), type(value), encoded))
end

local nan = 0 / 0
local options = {vectorarray = true}
local nonfinite = vector3(nan, math.huge, -math.huge)
record("vector2", json.encode(vector2(-1, 0.5), options))
record("vector3", json.encode(vector3(1, 2, 3), options))
record("vector4", json.encode(vector4(1, 2, 3, 4), options))
record("quat", json.encode(quat(1, 2, 3, 4), options))
record("nonfinite_vector", json.encode(nonfinite, options))
record("nonfinite_quat", json.encode(quat(-math.huge, nan, 2, math.huge), options))
record("nested", json.encode({v = nonfinite}, options))
record("disabled", json.encode(nonfinite, {vectorarray = false}))
record("default", json.encode(nonfinite))
record("single_line", json.encode(nonfinite, {vectorarray = true, pretty = true, single_line = true}))
record("pretty", json.encode(vector2(1, 2), {vectorarray = 0, pretty = true}))
print(prefix .. "complete")
