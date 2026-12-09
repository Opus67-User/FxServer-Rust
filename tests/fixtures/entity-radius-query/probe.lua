local hash = 0xdffba12f
local radius_names = {}
local rows = {}
local model_hash = joaat or GetHashKey
local function as_names(result)
    if type(result) ~= "table" then return type(result) .. "=" .. tostring(result) end
    local names = {}
    for _, handle in ipairs(result) do names[#names + 1] = radius_names[handle] or "unknown" end
    return "table=" .. table.concat(names, ",")
end
local function raw(x, y, z, radius, kind, sort, bytes)
    return Citizen.InvokeNative(hash, x, y, z, radius, kind, sort, bytes, #bytes, Citizen.ResultAsObject2())
end
local function check(label, method, ...)
    local row = "RADIUS|" .. label .. "|true|" .. as_names(method(...))
    rows[#rows + 1] = row
    print(row)
end
for _, item in ipairs({{"far", "adder", 13, 0}, {"near", "blista", 11, 0}, {"edge", "adder", 15, 0}, {"above", "adder", 10, 4}}) do
    local handle = CreateVehicleServerSetter(model_hash(item[2]), "automobile", item[3] + 0.0, 10.0, item[4] + 20.0, 0.0)
    radius_names[handle] = item[1]
end
local get = GetEntitiesInRadius
check("unsorted", get, 10.0, 10.0, 20.0, 5.0, 2, false, {})
check("sorted", get, 10.0, 10.0, 20.0, 5.0, 2, true, {})
check("hash.sorted", raw, 10.0, 10.0, 20.0, 5.0, 2, true, string.char(0x90))
local packed_models = string.char(0x91, 0xd2) .. string.pack(">i4", model_hash("adder"))
check("hash.models", raw, 10.0, 10.0, 20.0, 5.0, 2, true, packed_models)
check("models", get, 10.0, 10.0, 20.0, 5.0, 2, true, {model_hash("adder")})
check("negative", get, 10.0, 10.0, 20.0, -5.0, 2, true, {})
check("zero", get, 10.0, 10.0, 20.0, 0.0, 2, true, {})
check("wrong.kind", get, 10.0, 10.0, 20.0, 5.0, 1, true, {})
check("any.kind", get, 10.0, 10.0, 20.0, 5.0, 0, true, {})
check("models.omitted", get, 10.0, 10.0, 20.0, 5.0, 2, true)
check("models.hash.map", get, 10.0, 10.0, 20.0, 5.0, 2, true, {model=model_hash("adder")})
check("unsigned", get, 10.0, 10.0, 20.0, 5.0, 2, true, {model_hash("adder") & 0xffffffff})
check("float.model", get, 10.0, 10.0, 20.0, 5.0, 2, true, {model_hash("adder") + 0.0})
check("string.model", get, 10.0, 10.0, 20.0, 5.0, 2, true, {tostring(model_hash("adder"))})
check("sparse.models", get, 10.0, 10.0, 20.0, 5.0, 2, true, {[2]=model_hash("adder")})
check("sort.low.byte", get, 10.0, 10.0, 20.0, 5.0, 2, 256, {})
SetConvar("entity_radius_rows", table.concat(rows, "\n"))

Citizen.CreateThread(function()
    for handle, name in pairs(radius_names) do if name == "near" then DeleteEntity(handle) end end
    Citizen.Wait(500)
    check("deleted", get, 10.0, 10.0, 20.0, 5.0, 2, true, {})
    print("RADIUS|done")
end)
