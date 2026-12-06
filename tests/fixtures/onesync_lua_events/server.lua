local players = {}
local count = 0
local accepted, rejected, removed
local vehicle

local function wait_until(predicate)
    for _ = 1, 200 do
        if predicate() then return true end
        Wait(50)
    end
    return false
end

AddEventHandler('onesyncLua:private', function()
    print('ONESYNC-LUA|unexpected|private')
end)

AddEventHandler('entityCreating', function(entity)
    if entity == rejected then
        CancelEvent()
        print('ONESYNC-LUA|canceled')
    end
end)

AddEventHandler('entityCreated', function(entity)
    if entity == vehicle then accepted = true end
    if entity == rejected then print('ONESYNC-LUA|unexpected|accepted-rejection') end
end)

AddEventHandler('entityRemoved', function(entity)
    if entity == rejected then
        removed = true
        print('ONESYNC-LUA|removed-canceled')
    elseif entity == vehicle then
        print('ONESYNC-LUA|removed-vehicle')
    end
end)

RegisterNetEvent('onesyncLua:ready', function(value, data)
    local player = source
    if type(player) ~= 'number' or value ~= 'a\0b' or type(data) ~= 'table' or data.ready ~= true then
        print('ONESYNC-LUA|unexpected|arguments')
        return
    end
    if players[player] then return end
    players[player] = true
    count = count + 1
    Wait(0)
    TriggerClientEvent('onesyncLua:target', player, player, value)
    if count ~= 2 then return end
    count = count + 1
    TriggerClientEvent('onesyncLua:broadcast', -1, 2)

    local other
    for id in pairs(players) do
        if id ~= player then other = id end
    end
    if not wait_until(function()
        return GetPlayerPed(other) ~= 0 and GetPlayerPed(player) ~= 0
    end) then
        print('ONESYNC-LUA|unexpected|peds')
        return
    end

    SetPlayerRoutingBucket(player, 7)
    assert(GetPlayerRoutingBucket(player) == 7)
    vehicle = CreateVehicle('adder', 205.5, -938.0, 30.7, 0.0, true, true)
    assert(vehicle ~= 0)
    if not wait_until(function() return accepted end) then
        print('ONESYNC-LUA|unexpected|vehicle-create-timeout')
        return
    end
    local netId = NetworkGetNetworkIdFromEntity(vehicle)
    local owner = NetworkGetEntityOwner(vehicle)
    print(('ONESYNC-LUA|vehicle|%d|%d'):format(netId, owner))
    assert(netId > 0 and NetworkGetEntityFromNetworkId(netId) == vehicle)
    assert(GetEntityType(vehicle) == 2 and DoesEntityExist(vehicle))
    SetEntityRoutingBucket(vehicle, 0)
    assert(GetEntityRoutingBucket(vehicle) == 0)
    if owner == player then
        SetPlayerRoutingBucket(other, 7)
        SetPlayerRoutingBucket(player, 0)
    end
    local isolated = owner == player and other or player
    Entity(vehicle).state.onesyncProbe = 'vehicle-state'
    Player(owner).state.onesyncProbe = 'player-state'
    GlobalState.onesyncProbe = 'global-state'
    TriggerClientEvent('onesyncLua:isolation', isolated, netId)

    Wait(3500)
    SetPlayerRoutingBucket(isolated, 0)
    TriggerClientEvent('onesyncLua:observe', -1, netId, owner)

    rejected = CreateVehicle('adder', 210.0, -941.0, 30.7, 0.0, true, true)
    assert(rejected ~= 0 and rejected ~= vehicle)
    if not wait_until(function() return removed end) or DoesEntityExist(rejected) then
        print('ONESYNC-LUA|unexpected|cancel-timeout')
    end
end)
