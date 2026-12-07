local event = 'fxrust:stateBagProbe:'
local key = 'fxrustStateBagProbe'

local function wait_until(predicate)
    for _ = 1, 160 do
        if predicate() then return true end
        Wait(50)
    end
    return false
end

local function get_vehicle(netId)
    if NetworkDoesEntityExistWithNetworkId(netId) then
        local vehicle = NetToVeh(netId)
        if vehicle ~= 0 then return vehicle end
    end
end

local function run_step(netId, owner, action, entityValue, playerValue)
    if action == 'absent' then
        Wait(500)
        return get_vehicle(netId) == nil
    end
    local vehicle
    if not wait_until(function()
        vehicle = get_vehicle(netId)
        return vehicle ~= nil
    end) then return false end

    if action == 'write-denied' then
        if NetworkHasControlOfEntity(vehicle) then return false end
        local entitySent = pcall(function() Entity(vehicle).state:set(key, 'denied', true) end)
        local playerSent = pcall(function() Player(owner).state:set(key, 'denied-player', true) end)
        print(('STATE-BAG-PROBE|client|non-owner-call|%s|%s'):format(tostring(entitySent), tostring(playerSent)))
        return true
    end
    if action == 'write' then
        if not NetworkHasControlOfEntity(vehicle) then return false end
        Entity(vehicle).state:set(key, 'owner', true)
        LocalPlayer.state:set(key, 'owner-player', true)
        return true
    end
    if action == 'migrate' then
        if not wait_until(function() return NetworkHasControlOfEntity(vehicle) end) then return false end
        Entity(vehicle).state:set(key, 'migrated', true)
        return true
    end
    return wait_until(function()
        return Entity(vehicle).state[key] == entityValue and Player(owner).state[key] == playerValue
    end)
end

RegisterNetEvent(event .. 'step', function(case, ...)
    local passed = run_step(...)
    print(('STATE-BAG-PROBE|client|%s|%s'):format(case, tostring(passed)))
    TriggerServerEvent(event .. 'ack', case, passed)
end)

RegisterNetEvent(event .. 'rate', function(count)
    CreateThread(function()
        for index = 1, count do
            LocalPlayer.state:set('fxrustStateBagRateProbe' .. index, index, true)
        end
    end)
end)

CreateThread(function()
    while not NetworkIsSessionStarted() or PlayerPedId() == 0 do Wait(100) end
    local ped = PlayerPedId()
    SetEntityCoords(ped, 205.5, -938.0, 30.7, false, false, false, false)
    Wait(500)
    TriggerServerEvent(event .. 'ready')
end)
