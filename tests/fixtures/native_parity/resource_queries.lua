local count = GetNumResources()
assert(math.type(count) == "integer" and count >= 1, "GetNumResources result")

local names = {}
for index = 0, count - 1 do
    local name = GetResourceByFindIndex(index)
    assert(type(name) == "string" and not names[name], "GetResourceByFindIndex result")
    names[name] = true
end

assert(names[GetCurrentResourceName()], "GetResourceByFindIndex includes the running resource")
assert(GetResourceByFindIndex(-1) == nil, "GetResourceByFindIndex rejects a negative index")
assert(GetResourceByFindIndex(count) == nil, "GetResourceByFindIndex rejects an index at the count")

print("[native-parity] passed GetNumResources, GetResourceByFindIndex")
