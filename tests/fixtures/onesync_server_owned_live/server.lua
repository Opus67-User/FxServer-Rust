local players = {}
local ready = {}
local visible = {}
local removed = {}

local function both(records)
    return records[players[1]] and records[players[2]]
end

local function waitUntil(check)
    local limit = GetGameTimer() + 35000
    repeat
        if check() then return true end
        Wait(100)
    until GetGameTimer() >= limit
    return false
end

local function compare()
    local vehicle = CreateVehicleServerSetter(GetHashKey('blista'), 'automobile', 205.0, -936.0, 30.1, 150.0)
    local object = CreateObjectNoOffset(GetHashKey('prop_barrel_02a'), 204.0, -931.0, 30.2, true, true, false)
    if vehicle == 0 or object == 0 then
        print(('OWNED|failure|creation|%s|%s'):format(tostring(vehicle ~= 0), tostring(object ~= 0)))
        return
    end
    local vehicleId = NetworkGetNetworkIdFromEntity(vehicle)
    local objectId = NetworkGetNetworkIdFromEntity(object)
    print(('OWNED|created|%s|%s'):format(tostring(vehicleId > 0), tostring(objectId > 0)))
    Entity(vehicle).state:set('liveOwnershipProbe', 'vehicle', true)
    Entity(object).state:set('liveOwnershipProbe', 'object', true)
    for _, player in ipairs(players) do
        TriggerClientEvent('ownedProbe:inspect', player, vehicleId, objectId)
    end
    if not waitUntil(function() return both(visible) end) then
        print('OWNED|failure|missing-client-observations')
    else
        for index, player in ipairs(players) do
            print(('OWNED|visible|%d|%s'):format(index, visible[player]))
        end
    end
    local function hasOwner(entity)
        local owner = tonumber(NetworkGetEntityOwner(entity))
        return owner == players[1] or owner == players[2]
    end
    waitUntil(function() return hasOwner(vehicle) and hasOwner(object) end)
    print(('OWNED|assigned|%s|%s'):format(tostring(hasOwner(vehicle)), tostring(hasOwner(object))))

    DeleteEntity(vehicle)
    DeleteEntity(object)
    for _, player in ipairs(players) do
        TriggerClientEvent('ownedProbe:deletion', player, vehicleId, objectId)
    end
    if not waitUntil(function() return both(removed) end) then
        print('OWNED|failure|missing-deletion-observations')
    else
        for index, player in ipairs(players) do
            print(('OWNED|removed|%d|%s'):format(index, removed[player]))
        end
    end
    print('OWNED|done')
end

RegisterNetEvent('ownedProbe:ready', function()
    local id = tonumber(source)
    if #players == 2 or ready[id] then return end
    ready[id] = true
    players[#players + 1] = id
    if #players == 2 then CreateThread(compare) end
end)

RegisterNetEvent('ownedProbe:observed', function(vehicleModel, objectModel, vehicleBag, objectBag)
    local id = tonumber(source)
    if not ready[id] or visible[id] then return end
    visible[id] = ('%s|%s|%s|%s'):format(
        tostring(vehicleModel == true), tostring(objectModel == true),
        tostring(vehicleBag == true), tostring(objectBag == true))
end)

RegisterNetEvent('ownedProbe:removed', function(vehicleGone, objectGone)
    local id = tonumber(source)
    if not ready[id] or removed[id] then return end
    removed[id] = ('%s|%s'):format(tostring(vehicleGone == true), tostring(objectGone == true))
end)

print('OWNED|ready')
