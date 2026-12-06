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
    for _ = 1, 200 do
        if NetworkDoesEntityExistWithNetworkId(netId) then
            local vehicle = NetToVeh(netId)
            if vehicle ~= 0 and Entity(vehicle).state.onesyncProbe == 'vehicle-state'
                and Player(owner).state.onesyncProbe == 'player-state'
                and GlobalState.onesyncProbe == 'global-state' then
                print(('ONESYNC-LUA|observed-bags|%d|%d'):format(GetPlayerServerId(PlayerId()), netId))
                return
            end
        end
        Wait(50)
    end
    print('ONESYNC-LUA|unexpected|observe-timeout')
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
