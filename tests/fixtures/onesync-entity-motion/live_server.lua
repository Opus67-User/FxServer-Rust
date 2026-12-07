local recorded = false
RegisterNetEvent('motion_probe:report', function(id)
    if recorded then return end
    local vehicle = NetworkGetEntityFromNetworkId(id)
    if vehicle == 0 or NetworkGetEntityOwner(vehicle) ~= tonumber(source) then return end
    local linear = GetEntityVelocity(vehicle)
    local speed = GetEntitySpeed(vehicle)
    if math.abs(linear.x - 3) > 0.125 or math.abs(linear.y + 4) > 0.125 or
        math.abs(linear.z) > 0.125 or math.abs(speed - 5) > 0.125 then
        return
    end
    local angular = GetEntityRotationVelocity(vehicle)
    local raw = Citizen.InvokeNative
    local vector = Citizen.ResultAsVector()
    local linear_hash = raw(0xC14C9B6B, vehicle, vector)
    local angular_hash = raw(0x9BF8A73F, vehicle, vector)
    assert(linear.x == linear_hash.x and linear.y == linear_hash.y and linear.z == linear_hash.z)
    assert(angular.x == angular_hash.x and angular.y == angular_hash.y and angular.z == angular_hash.z)
    assert(speed == raw(0x9E1E4798, vehicle, Citizen.ResultAsFloat()))
    recorded = true
    print(('MOTION-LIVE|velocity|%d|%d|%d|%d'):format(
        math.floor(linear.x + 0.5), math.floor(linear.y + 0.5),
        math.floor(linear.z + 0.5), math.floor(speed + 0.5)))
    TriggerClientEvent('motion_probe:confirm', source)
end)
