local record = NativeParityResult
local count = record("resource.count", GetNumResources())
assert(math.type(count) == "integer" and count >= 1, "GetNumResources result")

local firstName = record("resource.index_zero", GetResourceByFindIndex(0))
assert(type(firstName) == "string", "GetResourceByFindIndex result at zero")
local names = {[firstName] = true}
for index = 1, count - 1 do
    local name = GetResourceByFindIndex(index)
    assert(type(name) == "string" and not names[name], "GetResourceByFindIndex result")
    names[name] = true
end

local resource = record("resource.current_name", GetCurrentResourceName())
assert(names[resource], "GetResourceByFindIndex includes the running resource")
assert(record("resource.index_negative", GetResourceByFindIndex(-1)) == nil, "GetResourceByFindIndex rejects a negative index")
assert(record("resource.index_at_count", GetResourceByFindIndex(count)) == nil, "GetResourceByFindIndex rejects an index at the count")

assert(type(record("resource.state_own", GetResourceState(resource))) == "string", "GetResourceState result type")
local missing = record("resource.state_missing", GetResourceState("fxserver_rust_parity_missing_resource"))
assert(missing == "missing", "GetResourceState missing resource")

print("[native-parity] passed GetNumResources, GetResourceByFindIndex")
