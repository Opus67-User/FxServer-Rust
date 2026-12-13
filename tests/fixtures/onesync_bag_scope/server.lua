local owner, observer
local reports = {}
local count = 0

AddStateBagChangeHandler(nil, nil, function(bag, key)
    if bag == 'player:' .. tostring(owner) and key:match('^probeBurst%d+$') then
        count = count + 1
    end
end)

RegisterNetEvent('scopeBag:ready', function()
    local player = tonumber(source)
    if not owner then
        owner = player
        Player(owner).state:set('probeInitial', 'initial', true)
        print('OBS|primary')
        return
    end
    if observer or player == owner then return end
    observer = player
    Wait(2500)
    Player(owner).state:set('probeOwner', 'visible', true)
    GlobalState.probeControl = 'visible'
    TriggerClientEvent('scopeBag:observe', owner, owner)
    TriggerClientEvent('scopeBag:observe', observer, owner)
end)

RegisterNetEvent('scopeBag:report', function(global, value, initial)
    local player = tonumber(source)
    if (player ~= owner and player ~= observer) or reports[player] then return end
    reports[player] = ('%s|%s|%s'):format(tostring(global), tostring(value), tostring(initial))
    if not reports[owner] or not reports[observer] then return end
    print('OBS|owner|' .. reports[owner])
    print('OBS|observer|' .. reports[observer])
    TriggerClientEvent('scopeBag:burst', owner)
    SetTimeout(5000, function()
        print(('OBS|count|%d'):format(count))
    end)
end)
