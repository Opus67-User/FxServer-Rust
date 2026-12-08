local seen = {}
local owner, observer
local vehicles, ids
local started, awaitingDrop

local function waitUntil(check, milliseconds)
    local startedAt = GetGameTimer()
    repeat
        if check() then return true end
        Wait(100)
    until GetGameTimer() - startedAt >= milliseconds
    return false
end

local function matchesOwner(player, entity)
    return entity ~= 0 and tonumber(NetworkGetEntityOwner(entity)) == player
end

local function marker(name, values)
    print(('ORPHAN|%s|%s|%s|%s'):format(name,
        tostring(values[1]), tostring(values[2]), tostring(values[3])))
end

RegisterNetEvent('orphanProbe:ready', function()
    local player = tonumber(source)
    if started or seen[player] then return end
    seen[player] = true
    if not owner then
        owner = player
        return
    end
    owner, observer = math.min(owner, player), math.max(owner, player)
    started = true
    TriggerClientEvent('orphanProbe:create', owner)
end)

RegisterNetEvent('orphanProbe:created', function(id0, id1, id2)
    if tonumber(source) ~= owner or ids then return end
    ids = {id0, id1, id2}
    CreateThread(function()
        local assigned = waitUntil(function()
            vehicles = {}
            for index, id in ipairs(ids) do
                vehicles[index] = NetworkGetEntityFromNetworkId(id)
                if not matchesOwner(owner, vehicles[index]) then return false end
            end
            return #vehicles == 3
        end, 30000)
        if not assigned then
            print('ORPHAN|failure|initial-owner')
            return
        end
        local modes = {}
        for index, vehicle in ipairs(vehicles) do
            SetEntityOrphanMode(vehicle, index - 1)
            modes[index] = GetEntityOrphanMode(vehicle)
        end
        marker('modes', modes)
        TriggerClientEvent('orphanProbe:observe', observer, table.unpack(ids))
    end)
end)

RegisterNetEvent('orphanProbe:before', function(first, second, third)
    if tonumber(source) ~= observer or awaitingDrop then return end
    marker('before', {first, second, third})
    awaitingDrop = first == true and second == true and third == true
    print(awaitingDrop and 'ORPHAN|disconnect-now' or 'ORPHAN|failure|initial-visibility')
end)

AddEventHandler('playerDropped', function()
    if tonumber(source) ~= owner or not awaitingDrop then return end
    awaitingDrop = false
    CreateThread(function()
        Wait(12000)
        local outcome = {}
        for index, entity in ipairs(vehicles) do
            local exists = DoesEntityExist(entity)
            if not exists or exists == 0 then
                outcome[index] = 'missing'
            elseif matchesOwner(observer, entity) then
                outcome[index] = 'observer'
            else
                outcome[index] = 'unassigned'
            end
        end
        marker('after-server', outcome)
        TriggerClientEvent('orphanProbe:after', observer, table.unpack(ids))
    end)
end)

RegisterNetEvent('orphanProbe:observed', function(first, second, third)
    if tonumber(source) ~= observer or not vehicles then return end
    marker('after-client', {first, second, third})
    print('ORPHAN|done')
end)

print('ORPHAN|ready')
