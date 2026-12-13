local query = HasEntityBeenMarkedAsNoLongerNeeded
local hash = 0x9c9a3be0
local function row(label, method, handle)
    local result = method(handle)
    print("ENTITY-RELEASE|" .. label .. "|" .. type(result) .. "=" .. tostring(result))
end
local function probe(phase, handle)
    row(phase .. ".named", query, handle)
    row(phase .. ".hash", function(value) return Citizen.InvokeNative(hash, value) end, handle)
    row(phase .. ".int", function(value) return Citizen.InvokeNative(hash, value, Citizen.ResultAsInteger()) end, handle)
end
Citizen.CreateThread(function()
    probe("zero", 0)
    local car = CreateVehicleServerSetter(GetHashKey("adder"), "automobile", 10.0, 10.0, 20.0, 0.0)
    probe("created", car)
    DeleteEntity(car)
    local deadline = GetGameTimer() + 100
    for _ = 1, 150000 do
        if not DoesEntityExist(car) or GetGameTimer() >= deadline then break end
    end
    assert(not DoesEntityExist(car), "replication did not process deletion before the deadline")
    probe("pending", car)
    print("ENTITY-RELEASE|ready")
end)
RegisterNetEvent("entity_release:probe", function(id, phase)
    local entity = NetworkGetEntityFromNetworkId(id)
    assert(entity ~= 0, "missing vehicle during " .. phase)
    probe(phase, entity)
    TriggerClientEvent("entity_release:done", source)
    if phase == "parked" then print("ENTITY-RELEASE|done") end
end)
