local seen = {}
local owner, observer
local vehicles, ids
local started, awaitingDrop
local occupied = GetConvarInt('orphan_probe_occupied', 0) == 1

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
    TriggerClientEvent('orphanProbe:create', owner, occupied)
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
        TriggerClientEvent('orphanProbe:observe', observer, occupied, table.unpack(ids))
    end)
end)

RegisterNetEvent('orphanProbe:before', function(first, second, third)
    if tonumber(source) ~= observer or awaitingDrop then return end
    marker('before', {first, second, third})
    if first ~= true or second ~= true or third ~= true then
        print('ORPHAN|failure|initial-visibility')
        return
    end
    CreateThread(function()
        if occupied then
            local function inVehicle(player)
                local ped = GetPlayerPed(tostring(player))
                return ped ~= 0 and GetVehiclePedIsIn(ped, false) == vehicles[1]
            end
            if not waitUntil(function() return inVehicle(owner) and inVehicle(observer) end, 15000) then
                print('ORPHAN|failure|initial-occupancy')
                return
            end
            print('ORPHAN|occupied|true')
        end
        awaitingDrop = true
        print('ORPHAN|disconnect-now')
    end)
end)

AddEventHandler('playerDropped', function()
    if tonumber(source) ~= owner or not awaitingDrop then return end
    awaitingDrop = false
    if occupied then print('ORPHAN|owner-drop') end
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

RegisterNetEvent('orphanProbe:observed', function(first, second, third, seated)
    if tonumber(source) ~= observer or not vehicles then return end
    marker('after-client', {first, second, third})
    if occupied then
        print('ORPHAN|after-seat|' .. tostring(seated == true))
    end
    print('ORPHAN|done')
end)

print('ORPHAN|ready')
