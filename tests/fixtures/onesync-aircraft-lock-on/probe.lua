local function target(value, expected)
    if type(value) == "number" and value ~= 0 then
        return value == expected and "player" or "unexpected"
    end
    return type(value) .. "=" .. tostring(value)
end

local function report(phase, entity, expected)
    local mode = GetVehicleHomingLockonState(entity)
    local mode_hash = Citizen.InvokeNative(0xfbde9fd8, entity, Citizen.ResultAsInteger())
    local target_named = GetVehicleLockOnTarget(entity)
    local target_hash = Citizen.InvokeNative(0x4a557117, entity, Citizen.ResultAsInteger())
    print(("AIRCRAFT-LOCK-ON|%s|%s=%s|%s=%s|%s|%s"):format(
        phase, type(mode), tostring(mode), type(mode_hash), tostring(mode_hash),
        target(target_named, expected), target(target_hash, expected)))
end

AddEventHandler("entityCreated", function(entity)
    if GetEntityModel(entity) == GetHashKey("lazer") then SetEntityOrphanMode(entity, 2) end
end)

RegisterNetEvent("aircraft_lock_on:probe", function(id, phase)
    local entity = NetworkGetEntityFromNetworkId(id)
    assert(entity ~= 0, "missing plane during " .. phase)
    report(phase, entity, GetPlayerPed(tostring(source)))
    TriggerClientEvent("aircraft_lock_on:done", source)
    if phase == "cleared" then print("AIRCRAFT-LOCK-ON|done") end
end)

report("zero", 0)
Citizen.CreateThread(function()
    local car = CreateVehicleServerSetter(GetHashKey("adder"), "automobile", 0.0, 0.0, 0.0, 0.0)
    report("automobile", car)
    print("AIRCRAFT-LOCK-ON|ready")
end)
