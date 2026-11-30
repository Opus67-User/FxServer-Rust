local record = NativeParityResult

local before = GetGameTimer()
local after = GetGameTimer("ignored")
assert(record("runtime.timer_type", math.type(after)) == "integer")
assert(record("runtime.timer_count", select("#", GetGameTimer())) == 1)
assert(record("runtime.timer_monotonic", before >= 0 and after >= before))

local instance = GetInstanceId()
assert(record("runtime.instance_type", math.type(instance)) == "integer")
assert(record("runtime.instance_count", select("#", GetInstanceId("ignored"))) == 1)
assert(record("runtime.instance_stable", GetInstanceId() == instance))
assert(record("runtime.instance_range", instance >= 0 and instance <= 32767))

local resource = GetCurrentResourceName()
local path = GetResourcePath(resource):gsub("\\", "/")
assert(record("file.resource_path_leaf", path:gsub("/+$", ""):match("([^/]+)$")) == resource)
assert(record("file.missing_resource_path", GetResourcePath("fxserver_rust_missing_path")) == nil)
local content = LoadResourceFile(resource, "probe-data.txt")
assert(record("file.contents", content) == "fxserver-parity\n" or content == "fxserver-parity\r\n")
assert(record("file.missing", LoadResourceFile(resource, "missing-probe-data.txt")) == nil)
local stopped_manifest = LoadResourceFile("native_parity_stopped", "fxmanifest.lua")
assert(record("file.stopped_resource_read", stopped_manifest:find("available while stopped", 1, true) ~= nil))
assert(record("file.missing_resource_write", SaveResourceFile("fxserver_rust_missing_path", "unused.txt", "data", -1)) == false)

print("[native-parity] passed GetGameTimer, GetInstanceId, GetResourcePath, LoadResourceFile, SaveResourceFile")
