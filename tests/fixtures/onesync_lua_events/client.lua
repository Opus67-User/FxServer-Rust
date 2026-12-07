local complete = false

RegisterNetEvent('onesyncLua:target', function(player, value)
    if player == GetPlayerServerId(PlayerId()) and value == 'a\0b' then
        complete = true
        print(('ONESYNC-LUA|target|%d'):format(player))
    else
        print('ONESYNC-LUA|unexpected|target')
    end
end)

RegisterNetEvent('onesyncLua:broadcast', function(count)
    if count == 2 then
        print(('ONESYNC-LUA|broadcast|%d'):format(GetPlayerServerId(PlayerId())))
    end
end)

RegisterNetEvent('onesyncLua:isolation', function(netId)
    Wait(1500)
    if NetworkDoesEntityExistWithNetworkId(netId) then
        print('ONESYNC-LUA|unexpected|cross-bucket')
    else
        print(('ONESYNC-LUA|isolated|%d'):format(GetPlayerServerId(PlayerId())))
    end
end)

RegisterNetEvent('onesyncLua:observe', function(netId, owner)
    local vehicleAvailable, entityBag, playerBag, globalBag
    for _ = 1, 200 do
        local vehicle = NetworkDoesEntityExistWithNetworkId(netId) and NetToVeh(netId) or 0
        vehicleAvailable = vehicle ~= 0
        entityBag = vehicleAvailable and Entity(vehicle).state.onesyncProbe == 'vehicle-state'
        playerBag = Player(owner).state.onesyncProbe == 'player-state'
        globalBag = GlobalState.onesyncProbe == 'global-state'
        if vehicleAvailable and entityBag and playerBag and globalBag then
            print(('ONESYNC-LUA|observed-bags|%d|%d'):format(GetPlayerServerId(PlayerId()), netId))
            return
        end
        Wait(50)
    end
    print(('ONESYNC-LUA|unexpected|observe-timeout vehicle=%s entity=%s player=%s global=%s')
        :format(tostring(vehicleAvailable), tostring(entityBag), tostring(playerBag), tostring(globalBag)))
end)

CreateThread(function()
    while not NetworkIsSessionStarted() do Wait(100) end
    for _ = 1, 40 do
        if complete then return end
        TriggerServerEvent('onesyncLua:private')
        TriggerServerEvent('onesyncLua:ready', 'a\0b', { ready = true })
        Wait(1000)
    end
    print('ONESYNC-LUA|unexpected|event-timeout')
end)
