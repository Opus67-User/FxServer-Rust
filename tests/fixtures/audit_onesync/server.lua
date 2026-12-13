local stages = {
    {'inherit-inactive', 'inactive'},
    {'inherit-strict', 'strict'},
    {'override-inactive', 'strict', 'inactive'},
    {'override-strict', 'inactive', 'strict'}
}
local player, current
local attempts = {}

local function inventory(stage)
    if GetConvar('audit_lifetimes', '0') ~= '1' then return end
    local states = {}
    for i, handle in ipairs(attempts) do
        states[i] = handle ~= 0 and DoesEntityExist(handle)
            and tostring(GetEntityRoutingBucket(handle)) or '-'
    end
    print(('OBS|inventory|%s|%d|%d|%s'):format(stage, #GetAllVehicles(), #GetAllObjects(), table.concat(states, ',')))
end

local returned
RegisterNetEvent('audit:view', function(index, seen, control)
    if not returned or tonumber(source) ~= player or index ~= returned then return end
    print(('OBS|return|%d|%s|%s'):format(index, tostring(seen), tostring(control)))
    returned = nil
end)

local function revisit()
    for _, index in ipairs({1,3}) do
        SetPlayerRoutingBucket(player, 100 + index)
        Wait(2000)
        local vehicle = attempts[index]
        local live = vehicle ~= 0 and DoesEntityExist(vehicle)
        local id = live and NetworkGetNetworkIdFromEntity(vehicle) or 0
        returned = index
        TriggerClientEvent('audit:inspect', player, index, id)
        local deadline = GetGameTimer() + 5000
        while returned and GetGameTimer() < deadline do Wait(50) end
        assert(not returned, 'missing return observation')
        if live then DeleteEntity(vehicle) end
    end
    SetPlayerRoutingBucket(player, 0)
    Wait(1000)
    inventory('cleanup')
end

RegisterNetEvent('audit:retired', function(index, seen, control)
    if tonumber(source) ~= player or type(index) ~= 'number' or not stages[index] then return end
    print(('OBS|client|%d|%s|%s'):format(index, tostring(seen), tostring(control)))
    inventory('retired' .. index)
end)

local function advance(index)
    current = index
    local stage = stages[index]
    if not stage then
        SetPlayerRoutingBucket(player, 0)
        Wait(1200)
        TriggerClientEvent('audit:edges', player)
        return
    end
    SetConvar('sv_entityLockdown', stage[2])
    local bucket = 100 + index
    if stage[3] then SetRoutingBucketEntityLockdownMode(bucket, stage[3]) end
    SetPlayerRoutingBucket(player, bucket)
    Wait(900)
    TriggerClientEvent('audit:create', player, index, GetConvar('audit_lifetimes', '0') == '1')
end

RegisterNetEvent('audit:ready', function()
    if player then return end
    player = tonumber(source)
    CreateThread(function()
        advance(GetConvar('audit_edges_only', '0') == '1' and 5 or 1)
    end)
end)

RegisterNetEvent('audit:created', function(index, id)
    if tonumber(source) ~= player or index ~= current or not stages[index] then return end
    local entity = NetworkGetEntityFromNetworkId(id)
    attempts[index] = entity
    inventory(stages[index][1])
    local admitted = entity ~= 0 and DoesEntityExist(entity) and NetworkGetEntityOwner(entity) == player
        and GetEntityModel(entity) == GetHashKey('blista') and GetEntityPopulationType(entity) == 7
        and GetEntityRoutingBucket(entity) == 100 + index
    print(('AUDIT|%s|%s|%s|%s'):format(stages[index][1], GetConvar('sv_entityLockdown', ''),
        tostring(id > 0), tostring(admitted)))
    CreateThread(function() advance(index + 1) end)
end)

RegisterNetEvent('audit:objects', function(ids)
    if tonumber(source) ~= player or current ~= 5 or #ids ~= 5 then return end
    current = 6
    CreateThread(function()
        Wait(2000)
        local objects = {}
        for i, id in ipairs(ids) do
            local entity = NetworkGetEntityFromNetworkId(id)
            assert(entity ~= 0 and DoesEntityExist(entity) and NetworkGetEntityOwner(entity) == player)
            objects[i] = entity
        end
        local function position(i) return GetEntityCoords(objects[i]) end
        local x1, y1, x2, y2 = position(1).x, position(2).y, position(3).x, position(4).y
        for i = 1, 5 do
            local p = position(i)
            local inside = p.x >= x1 and p.y >= y1 and p.x < x2 and p.y < y2
            assert(inside == (i == 1 or i == 2 or i == 5))
        end
        print(('AUDIT|bounds|%.9f %.9f %.9f %.9f'):format(x1, y1, x2, y2))
        inventory('bounds')
        Wait(4000)
        inventory('remaining')
        local result = {}
        for i, entity in ipairs(objects) do result[i] = DoesEntityExist(entity) and '1' or '0' end
        print('AUDIT|remaining|' .. table.concat(result))
        Wait(2000)
        for _, entity in ipairs(objects) do
            if DoesEntityExist(entity) then DeleteEntity(entity) end
        end
        if GetConvar('audit_lifetimes', '0') == '1' then revisit() end
        print('AUDIT|done')
    end)
end)
