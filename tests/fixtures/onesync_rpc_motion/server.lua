local ready, responses, car, ped, phase = {}, {}
local function inspect(name, delay)
    phase, responses = name, {}
    TriggerClientEvent('motion:inspect', -1, phase, delay, NetworkGetNetworkIdFromEntity(car))
end

RegisterNetEvent('motion:ready', function()
    ready[tonumber(source)] = true
    if phase or not ready[1] or not ready[2] then return end
    phase = 'start'
    ped = GetPlayerPed(1)
    car = CreateVehicle(GetHashKey('blista'), 211.0, -936.0, 30.0, 90.0, true, true)
    local limit = GetGameTimer() + 15000
    while not DoesEntityExist(car) and GetGameTimer() < limit do Wait(100) end
    assert(DoesEntityExist(car))
    SetEntityCoords(ped, 208.0, -942.0, 30.0, false, false, false, false)
    SetVehicleDoorsLocked(car, 1)
    inspect('position', 4500)
end)

RegisterNetEvent('motion:report', function(stage, value)
    local id = tonumber(source)
    if stage ~= phase or responses[id] or type(value) ~= 'string' then return end
    responses[id] = value
    if not responses[1] or not responses[2] then return end
    print(('CHECK|%s|%s|%s'):format(stage, responses[1], responses[2]))
    if phase == 'position' then
        TaskPlayAnim(ped, 'anim@mp_player_intcelebrationmale@salute', 'salute', 8.0, -8.0, -1, 1, 1.0, false, false, false)
        inspect('animation', 2500)
    elseif phase == 'animation' then
        ClearPedTasks(ped)
        inspect('clear', 1800)
    elseif phase == 'clear' then
        TaskGoStraightToCoord(ped, 208.0, -938.0, 30.5, 1.5, 7500, 0.0, 0.2)
        inspect('walk', 5500)
    elseif phase == 'walk' then
        TaskWarpPedIntoVehicle(ped, car, -1)
        inspect('driver', 3000)
    elseif phase == 'driver' then
        TaskLeaveVehicle(ped, car, 16)
        inspect('exit', 2500)
    elseif phase == 'exit' then
        SetPedIntoVehicle(ped, car, 0)
        inspect('passenger', 2500)
    elseif phase == 'passenger' then
        TaskLeaveAnyVehicle(ped, 0, 16)
        inspect('leave-any', 2500)
    elseif phase == 'leave-any' then
        SetPedCanRagdoll(ped, true)
        SetPedToRagdoll(ped, 6000, 6000, 0, false, false, false)
        inspect('ragdoll', 1800)
    else
        phase = 'done'
        ClearPedTasksImmediately(ped)
        DeleteEntity(car)
        print('CHECK|done')
    end
end)
