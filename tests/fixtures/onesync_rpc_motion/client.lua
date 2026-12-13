local dict = 'anim@mp_player_intcelebrationmale@salute'
RegisterNetEvent('motion:inspect', function(phase, delay, id)
    Wait(delay)
    local player = GetPlayerFromServerId(1)
    if player == -1 or not NetworkDoesEntityExistWithNetworkId(id) then
        TriggerServerEvent('motion:report', phase, 'missing')
        return
    end
    local ped, car = GetPlayerPed(player), NetToVeh(id)
    local result
    if phase == 'position' or phase == 'walk' then
        local pos = GetEntityCoords(ped)
        result = math.abs(pos.x - 208.0) < 1 and math.abs(pos.y - (phase == 'position' and -942.0 or -938.0)) < 1
    elseif phase == 'animation' or phase == 'clear' then
        result = IsEntityPlayingAnim(ped, dict, 'salute', 3)
    elseif phase == 'driver' or phase == 'passenger' then
        result = GetPedInVehicleSeat(car, phase == 'driver' and -1 or 0) == ped
    elseif phase == 'ragdoll' then
        result = IsPedRagdoll(ped)
    else
        result = IsPedInAnyVehicle(ped, false)
    end
    TriggerServerEvent('motion:report', phase, result and 'yes' or 'no')
end)

CreateThread(function()
    while not NetworkIsSessionStarted() or PlayerPedId() == 0 do Wait(100) end
    RequestAnimDict(dict)
    Wait(6000)
    TriggerServerEvent('motion:ready')
end)
