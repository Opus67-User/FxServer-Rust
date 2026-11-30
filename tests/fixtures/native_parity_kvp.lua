local record = NativeParityResult
local root = "fxserver_rust_kvp_parity_"
local textKey = root .. "text"
local binaryKey = root .. "binary"
local intKey = root .. "integer"
local floatKey = root .. "float"
local prefix = root .. "prefix_"

for _, key in ipairs({textKey, binaryKey, intKey, floatKey, prefix .. "a", prefix .. "b"}) do
    DeleteResourceKvp(key)
end

record("kvp.missing_string_count", select("#", GetResourceKvpString(root .. "missing")))
record("kvp.missing_string", GetResourceKvpString(root .. "missing"))
record("kvp.missing_int", GetResourceKvpInt(root .. "missing"))
record("kvp.missing_float", GetResourceKvpFloat(root .. "missing"))
local setStringResult = SetResourceKvp(textKey, "value\0suffix")
record("kvp.set_string_result", setStringResult)
record("kvp.set_string_count", select("#", SetResourceKvp(textKey, "value\0suffix")))
record("kvp.set_string_nosync_result", SetResourceKvpNoSync(binaryKey, string.char(255)))
record("kvp.set_int_result", SetResourceKvpInt(intKey, -17))
record("kvp.set_int_nosync_result", SetResourceKvpIntNoSync(root .. "integer_nosync", 29))
record("kvp.set_float_result", SetResourceKvpFloat(floatKey, 1.25))
record("kvp.set_float_nosync_result", SetResourceKvpFloatNoSync(root .. "float_nosync", -2.5))
record("kvp.flush_result", FlushResourceKvp())

record("kvp.string", GetResourceKvpString(textKey))
record("kvp.binary", GetResourceKvpString(binaryKey))
record("kvp.int", GetResourceKvpInt(intKey))
record("kvp.float", GetResourceKvpFloat(floatKey))
record("kvp.int_nosync", GetResourceKvpInt(root .. "integer_nosync"))
record("kvp.float_nosync", GetResourceKvpFloat(root .. "float_nosync"))
record("kvp.float_type", math.type(GetResourceKvpFloat(floatKey)))

SetResourceKvp(prefix .. "b", "")
SetResourceKvp(prefix .. "a", "")
local handle = StartFindKvp(prefix)
record("kvp.find_handle_type", math.type(handle))
record("kvp.find_first", FindKvp(handle))
record("kvp.find_second", FindKvp(handle))
record("kvp.find_exhausted_count", select("#", FindKvp(handle)))
record("kvp.find_exhausted", FindKvp(handle))
record("kvp.end_result", EndFindKvp(handle))
record("kvp.invalid_find_count", select("#", FindKvp(-1)))
record("kvp.invalid_find", FindKvp(-1))

record("kvp.delete_result", DeleteResourceKvp(textKey))
record("kvp.delete_nosync_result", DeleteResourceKvpNoSync(binaryKey))
DeleteResourceKvp(intKey)
DeleteResourceKvp(root .. "integer_nosync")
DeleteResourceKvp(floatKey)
DeleteResourceKvp(root .. "float_nosync")
DeleteResourceKvp(prefix .. "a")
DeleteResourceKvp(prefix .. "b")
record("kvp.final_flush_result", FlushResourceKvp())

record("kvp.deleted", GetResourceKvpString(textKey))
print("[native-parity] passed resource KVP typed reads, writes, deletion, and iteration")
