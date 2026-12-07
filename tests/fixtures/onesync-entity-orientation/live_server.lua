local recorded = false
RegisterNetEvent('orientation_probe:report', function(id)
    if recorded then return end
    local vehicle = NetworkGetEntityFromNetworkId(id)
    if vehicle == 0 or NetworkGetEntityOwner(vehicle) ~= tonumber(source) then return end
    local rotation = GetEntityRotation(vehicle)
    local heading = GetEntityHeading(vehicle)
    if math.abs(rotation.x - 15) > 0.2 or math.abs(rotation.y + 20) > 0.2 or
        math.abs(rotation.z + 35) > 0.2 or math.abs(heading - 325) > 0.2 then
        return
    end
    local ped = GetPlayerPed(tostring(source))
    if ped == 0 then return end
    local raw = Citizen.InvokeNative
    local vector = Citizen.ResultAsVector()
    local float = Citizen.ResultAsFloat()
    local hashed = raw(0x8FF45B04, vehicle, vector)
    assert(rotation.x == hashed.x and rotation.y == hashed.y and rotation.z == hashed.z)
    assert(heading == raw(0x972CC383, vehicle, float))
    assert(GetPedDesiredHeading(ped) == raw(0xC182F76E, ped, float))
    recorded = true
    print(('ORIENTATION-LIVE|rotation|%d|%d|%d|%d'):format(
        math.floor(rotation.x + 0.5), math.floor(rotation.y + 0.5),
        math.floor(rotation.z + 0.5), math.floor(heading + 0.5)))
    TriggerClientEvent('orientation_probe:confirm', source)
end)
