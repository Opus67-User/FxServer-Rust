local records = {}
CfxLuaHostProbeRecords = records

local function record(name, value)
    local kind = math.type(value) or type(value)
    local output = tostring(value)
    if kind == "string" then
        output = "0x" .. value:gsub(".", function(byte)
            return ("%02x"):format(byte:byte())
        end)
    end
    local entry = ("value %s %s %s"):format(name, kind, output)
    records[#records + 1] = entry
    print("[cfxlua-host] " .. entry)
end

assert(CfxLuaHostProbeValue == 42)
record("script.shared_value", CfxLuaHostProbeValue)
record("script.resource_name", GetCurrentResourceName())

local position
local sum
if type(vector3) == "function" then
    position = vector3(1, 2, 3)
    sum = position + vector3(3, 2, 1)
end
record("vector.constructor", type(vector3))
record("vector.value_type", position and type(position))
record("vector.component_sum", sum and sum.x + sum.y + sum.z)

local json_roundtrip
if type(json) == "table" and type(json.encode) == "function" and type(json.decode) == "function" then
    json_roundtrip = json.decode(json.encode({ flag = true, count = 23, label = "sample" }))
end
record("json.module", type(json))
record("json.flag", json_roundtrip and json_roundtrip.flag)
record("json.count", json_roundtrip and json_roundtrip.count)
record("json.label", json_roundtrip and json_roundtrip.label)

local packed
local unpacked
if type(msgpack) == "table" and type(msgpack.pack) == "function" and type(msgpack.unpack) == "function" then
    packed = msgpack.pack({ 23, false, "a\0b" })
    unpacked = msgpack.unpack(packed)
end
record("msgpack.module", type(msgpack))
record("msgpack.encoded_type", packed and type(packed))
record("msgpack.count", unpacked and unpacked[1])
record("msgpack.flag", unpacked and unpacked[2])
record("msgpack.binary", unpacked and unpacked[3])

local text_result
if type(load) == "function" then
    local chunk = assert(load("return 21 * 2", "=cfxlua-host-probe-text", "t"))
    text_result = chunk()
end
record("script.load", type(load))
record("script.text_result", text_result)
record("script.loadfile", type(loadfile))
record("script.dofile", type(dofile))

local error_status
local error_text
local trace
if type(xpcall) == "function" then
    error_status, error_text = xpcall(function()
        error("cfxlua-host-probe-error", 0)
    end, function(message)
        if type(debug) == "table" and type(debug.traceback) == "function" then
            trace = debug.traceback(message, 2)
        end
        return message
    end)
end
record("error.protected_call", type(xpcall))
record("error.status", error_status)
record("error.message", error_text)
record("error.trace_head", trace and trace:find("stack traceback:", 1, true) ~= nil)
record("error.trace_resource", trace and trace:find("probe.lua", 1, true) ~= nil)

print("[cfxlua-host] complete")
