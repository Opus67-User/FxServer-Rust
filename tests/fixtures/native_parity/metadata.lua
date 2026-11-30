local record = NativeParityResult
local resource = GetCurrentResourceName()

assert(record("metadata.count", GetNumResourceMetadata(resource, "author")) == 2)
assert(record("metadata.first", GetResourceMetadata(resource, "author", 0)) == "first")
assert(record("metadata.second", GetResourceMetadata(resource, "author", 1)) == "second")
assert(record("metadata.out_of_range", GetResourceMetadata(resource, "author", 2)) == nil)
assert(record("metadata.case_sensitive", GetResourceMetadata(resource, "AUTHOR", 0)) == nil)
assert(record("metadata.nul_key", GetResourceMetadata(resource, "author\0suffix", false)) == "first")
assert(record("metadata.nul_value", GetResourceMetadata(resource, "description", 0)) == "prefix")
assert(record("metadata.custom", GetResourceMetadata(resource, "custom_key", 0)) == "custom")
assert(record("metadata.missing_resource", GetNumResourceMetadata("fxserver_rust_missing_metadata", "author")) == 0)
assert(record("metadata.stopped", GetResourceMetadata("native_parity_stopped", "description", 0)) == "available while stopped")
assert(record("metadata.stopped_state", GetResourceState("native_parity_stopped")) == "stopped")
assert(record("metadata.missing_null_key", GetResourceMetadata("fxserver_rust_missing_metadata", nil, 0)) == nil)

print("[native-parity] passed GetNumResourceMetadata, GetResourceMetadata")
