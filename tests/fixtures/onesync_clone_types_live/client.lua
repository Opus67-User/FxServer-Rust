local function enabled(value)
    return value == true or value == 1
end

local function waitUntil(check, duration)
    local deadline = GetGameTimer() + duration
    repeat
        local result = check()
        if result then return result end
        Wait(100)
    until GetGameTimer() >= deadline
end

local function entityFor(id)
    if id > 0 and enabled(NetworkDoesEntityExistWithNetworkId(id)) then
        return NetworkGetEntityFromNetworkId(id)
    end
    return 0
end

CreateThread(function()
    if waitUntil(function()
        local position = GetEntityCoords(PlayerPedId())
        return enabled(NetworkIsPlayerActive(PlayerId())) and enabled(IsScreenFadedIn())
            and math.abs(position.x - 195) < 30 and math.abs(position.y + 934) < 30
    end, 90000) then
        TriggerServerEvent('cloneTypes:ready')
    end
end)

RegisterNetEvent('cloneTypes:mutual', function()
    local remote = waitUntil(function()
        for _, player in ipairs(GetActivePlayers()) do
            if player ~= PlayerId() and enabled(NetworkIsPlayerActive(player)) then return true end
        end
    end, 15000)
    TriggerServerEvent('cloneTypes:mutualReady', remote == true)
end)

RegisterNetEvent('cloneTypes:water', function()
    local ped = PlayerPedId()
    RequestCollisionAtCoord(-796.64, -1502.6, 1.0)
    SetEntityCoordsNoOffset(ped, -790.0, -1499.0, 3.0, false, false, true)
    local height = waitUntil(function()
        local found, z = GetWaterHeightNoWaves(-796.64, -1502.6, 3.0)
        if enabled(found) and type(z) == 'number' then return z end
    end, 15000)
    TriggerServerEvent('cloneTypes:waterReady', height or 1000)
end)

RegisterNetEvent('cloneTypes:inspect', function(phase, id, model, expectedType, x, y)
    local lastEntity, lastPosition
    local matches = waitUntil(function()
        local entity = entityFor(id)
        lastEntity = entity
        if phase == 'removed' then return entity == 0 end
        if entity == 0 or GetEntityType(entity) ~= expectedType or GetEntityModel(entity) ~= model then return false end
        local position = GetEntityCoords(entity)
        lastPosition = position
        return math.abs(position.x - x) <= 5 and math.abs(position.y - y) <= 5
    end, 9000)
    print(('CLONE-TYPES-CLIENT|%s|%s|%s|%s|%s'):format(
        phase, id, tostring(lastEntity), tostring(lastPosition), tostring(matches)))
    TriggerServerEvent('cloneTypes:observation', phase, id, matches == true)
end)

RegisterNetEvent('cloneTypes:makeDoor', function()
    local model = GetHashKey('v_ilev_bk_vaultdoor')
    RequestModel(model)
    if not waitUntil(function() return enabled(HasModelLoaded(model)) end, 6000) then
        TriggerServerEvent('cloneTypes:door', 0)
        return
    end
    local door = CreateObjectNoOffset(model, 208.0, -929.0, 31.0, true, true, true)
    SetModelAsNoLongerNeeded(model)
    if door == 0 then
        TriggerServerEvent('cloneTypes:door', 0)
        return
    end
    FreezeEntityPosition(door, true)
    local id = waitUntil(function()
        local value = NetworkGetNetworkIdFromEntity(door)
        if value > 0 then return value end
    end, 6000)
    TriggerServerEvent('cloneTypes:door', id or 0)
end)

RegisterNetEvent('cloneTypes:track', function()
    local ped = PlayerPedId()
    RequestCollisionAtCoord(145.5, -1748.3, 29.5)
    SetEntityCoordsNoOffset(ped, 145.5, -1748.3, 29.5, false, false, true)
    local ready = waitUntil(function()
        return enabled(HasCollisionLoadedAroundEntity(ped)) and GetEntityCoords(ped).y < -1740
    end, 14000)
    TriggerServerEvent('cloneTypes:atTrack', ready == true)
end)

RegisterNetEvent('cloneTypes:makeTrain', function()
    local names = {'freight', 'freightcar', 'freightcar2', 'freightgrain', 'freightcont1',
        'freightcont2', 'tankercar', 'freighttrailer', 'metrotrain'}
    local models = {}
    for _, name in ipairs(names) do
        local model = GetHashKey(name)
        if enabled(IsModelInCdimage(model)) then
            RequestModel(model)
            models[#models + 1] = model
        end
    end
    if not waitUntil(function()
        for _, model in ipairs(models) do
            if not enabled(HasModelLoaded(model)) then return false end
        end
        return true
    end, 12000) then
        TriggerServerEvent('cloneTypes:train', 0, 0)
        return
    end
    local engine = CreateMissionTrain(0, 139.8857, -1751.6703, 28.4542, true, true, true)
    for _, model in ipairs(models) do SetModelAsNoLongerNeeded(model) end
    if engine == 0 then
        TriggerServerEvent('cloneTypes:train', 0, 0)
        return
    end
    SetTrainSpeed(engine, 0.0)
    SetTrainCruiseSpeed(engine, 0.0)
    local carriage = GetTrainCarriage(engine, 1)
    local ids = waitUntil(function()
        if carriage == 0 then carriage = GetTrainCarriage(engine, 1) end
        local first = NetworkGetNetworkIdFromEntity(engine)
        local second = carriage ~= 0 and NetworkGetNetworkIdFromEntity(carriage) or 0
        if first > 0 and second > 0 and first ~= second then return {first, second} end
    end, 10000)
    ids = ids or {0, 0}
    TriggerServerEvent('cloneTypes:train', ids[1], ids[2])
end)

RegisterNetEvent('cloneTypes:takeTrain', function(id)
    waitUntil(function()
        local entity = entityFor(id)
        if entity == 0 then return false end
        if enabled(NetworkHasControlOfEntity(entity)) then return true end
        NetworkRequestControlOfEntity(entity)
    end, 2500)
end)

RegisterNetEvent('cloneTypes:inspectTrain', function(firstId, secondId, removed)
    local observed = waitUntil(function()
        local first = entityFor(firstId)
        local second = entityFor(secondId)
        if removed then return first == 0 and second == 0 end
        return first ~= 0 and second ~= 0 and enabled(IsThisModelATrain(GetEntityModel(first)))
            and GetTrainCarriage(first, 1) == second
    end, 12000)
    TriggerServerEvent('cloneTypes:trainObservation', removed, observed == true)
end)
