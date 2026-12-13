local ready, results = {}, {}
local running, car, marker
local particle = false

AddEventHandler('ptFxEvent', function(sender, event)
    if running and tonumber(sender) == 1 and event.assetHash then
        particle = true
        CancelEvent()
    end
end)

RegisterNetEvent('effects:ready', function()
    ready[tonumber(source)] = true
    if running or not ready[1] or not ready[2] then return end
    running = true
    local ped = GetPlayerPed(1)
    assert(ped ~= 0)
    SetPedArmour(ped, 67)
    SetPlayerInvincible('1', true)
    car = CreateVehicle(GetHashKey('blista'), 211.0, -936.0, 30.0, 90.0, true, true)
    local limit = GetGameTimer() + 15000
    while not DoesEntityExist(car) and GetGameTimer() < limit do Wait(100) end
    assert(DoesEntityExist(car))
    SetVehicleColours(car, 27, 38)
    SetVehicleNumberPlateText(car, 'RPC3889')
    SetVehicleDoorsLocked(car, 2)
    marker = AddBlipForCoord(211.0, -936.0, 30.0)
    SetBlipSprite(marker, 280)
    TriggerClientEvent('effects:check', -1, NetworkGetNetworkIdFromEntity(car))
end)

RegisterNetEvent('effects:report', function(report)
    local id = tonumber(source)
    if not running or results[id] or type(report) ~= 'string' then return end
    results[id] = report
    if not results[1] or not results[2] then return end
    for i = 1, 2 do print(('CHECK|player|%d|%s'):format(i, results[i])) end
    print('CHECK|particle|' .. tostring(particle))
    RemoveBlip(marker)
    SetPlayerInvincible('1', false)
    SetPedArmour(GetPlayerPed(1), 0)
    DeleteEntity(car)
    Wait(2000)
    TriggerClientEvent('effects:removed', -1)
end)

local finished = {}
RegisterNetEvent('effects:finish', function(exists)
    finished[tonumber(source)] = tostring(exists)
    if finished[1] and finished[2] then
        print('CHECK|marker-after-removal|' .. finished[1] .. '|' .. finished[2])
        print('CHECK|done')
    end
end)
