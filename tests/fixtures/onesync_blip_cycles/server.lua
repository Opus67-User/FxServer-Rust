local ready, replies, markers = {}, {}, {}
local car, ped, phase, actor
local function check(label)
    phase, replies = label, {}
    TriggerClientEvent('cycles:inspect', -1, phase, NetworkGetNetworkIdFromEntity(car), actor)
end

RegisterNetEvent('cycles:ready', function()
    if phase or ready[1] == tonumber(source) then return end
    ready[#ready + 1] = tonumber(source)
    if #ready < 2 then return end
    table.sort(ready)
    actor = ready[1]
    phase = 'start'
    ped = GetPlayerPed(actor)
    assert(ped ~= 0)
    car = CreateVehicle(GetHashKey('blista'), 211.0, -936.0, 30.0, 90.0, true, true)
    local limit = GetGameTimer() + 15000
    while not DoesEntityExist(car) and GetGameTimer() < limit do Wait(100) end
    assert(DoesEntityExist(car))
    SetVehicleCustomPrimaryColour(car, 37, 83, 121)
    SetVehicleCustomSecondaryColour(car, 151, 103, 27)
    SetVehicleBodyHealth(car, 735.0)
    SetVehicleDirtLevel(car, 9.0)
    SetPedArmour(ped, 52)
    SetPedConfigFlag(ped, 184, true)
    SetPlayerControl(tostring(actor), false, 0)
    FreezeEntityPosition(ped, true)
    SetEntityHeading(ped, 125.0)
    for i = 1, 2 do
        markers[i] = AddBlipForCoord(211.0, -936.0, 30.0)
        SetBlipSprite(markers[i], 280)
    end
    markers[3] = AddBlipForEntity(car)
    SetBlipSprite(markers[3], 162)
    check('created')
end)

RegisterNetEvent('cycles:report', function(label, result)
    local id = tonumber(source)
    if label ~= phase or replies[id] or type(result) ~= 'string' then return end
    replies[id] = result
    if not replies[ready[1]] or not replies[ready[2]] then return end
    for i = 1, 2 do print(('CHECK|%s|%d|%s'):format(phase, i, replies[ready[i]])) end
    if phase == 'created' then
        RemoveBlip(markers[1])
        SetPlayerControl(tostring(actor), true, 0)
        FreezeEntityPosition(ped, false)
        SetPedConfigFlag(ped, 184, false)
        TaskHandsUp(ped, 12000, ped, -1, true)
        check('first')
    elseif phase == 'first' then
        Citizen.InvokeNative(0xd8c3c1cd, Citizen.PointerValueIntInitialized(markers[2]))
        RemoveBlip(markers[3])
        ClearPedTasksImmediately(ped)
        SetPedArmour(ped, 0)
        check('removed')
    elseif phase == 'removed' then
        markers[4] = AddBlipForCoord(211.0, -936.0, 30.0)
        SetBlipSprite(markers[4], 280)
        check('recreated')
    elseif phase == 'recreated' then
        RemoveBlip(markers[4])
        check('final')
    else
        phase = 'done'
        DeleteEntity(car)
        print('CHECK|done')
    end
end)

print('CHECK|armed')
