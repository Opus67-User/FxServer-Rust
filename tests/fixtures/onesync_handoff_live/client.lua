local function await(timeout, predicate)
    local deadline = GetGameTimer() + timeout
    repeat
        local result = predicate()
        if result then return result end
        Wait(40)
    until GetGameTimer() >= deadline
end

CreateThread(function()
    while not IsScreenFadedIn() or not IsPlayerControlOn(PlayerId()) do Wait(300) end
    Wait(4000)
    TriggerServerEvent('control:ready')
end)

local function resolve(id)
    if NetworkDoesEntityExistWithNetworkId(id) then
        local entity = NetworkGetEntityFromNetworkId(id)
        if DoesEntityExist(entity) then return entity end
    end
end

local function control(entity)
    local has = NetworkHasControlOfEntity(entity)
    return has == true or has == 1
end

RegisterNetEvent('control:create', function(kind, name)
    local model = GetHashKey(name)
    RequestModel(model)
    if not await(10000, function() return HasModelLoaded(model) end) then
        TriggerServerEvent('control:created', kind, 0)
        return
    end
    local entity
    if kind == 'car' then
        entity = CreateVehicle(model, 202.0, -936.0, 40.0, 0.0, true, true)
    elseif kind == 'ped' then
        entity = CreatePed(4, model, 202.0, -936.0, 40.0, 0.0, true, true)
        SetBlockingOfNonTemporaryEvents(entity, true)
    else
        entity = CreateObjectNoOffset(model, 202.0, -936.0, 40.0, true, true, false)
    end
    SetModelAsNoLongerNeeded(model)
    FreezeEntityPosition(entity, true)
    local id = NetworkGetNetworkIdFromEntity(entity)
    SetNetworkIdCanMigrate(id, true)
    TriggerServerEvent('control:created', kind, id)
end)

RegisterNetEvent('control:take', function(tag, id)
    local entity = resolve(id)
    if entity and await(2400, function()
        if not DoesEntityExist(entity) then return false end
        if control(entity) then return true end
        NetworkRequestControlOfEntity(entity)
    end) then
        Entity(entity).state:set('probe', tag, true)
    end
    TriggerServerEvent('control:taken', tag)
end)

local observed, generation, last

RegisterNetEvent('control:watch', function(id)
    observed, generation, last = id, 0, nil
end)

local function read()
    local entity = observed and resolve(observed)
    local state = 'absent'
    if entity then
        local peer = NetworkGetEntityOwner(entity)
        state = ('%d/%d'):format(control(entity) and 1 or 0, peer == -1 and -1 or GetPlayerServerId(peer))
    end
    if state ~= last then
        generation, last = generation + 1, state
        TriggerServerEvent('control:transition', GetGameTimer(), generation, state)
    end
    return state
end

CreateThread(function()
    while true do
        if observed then read() end
        Wait(0)
    end
end)

RegisterNetEvent('control:sample', function(sequence)
    local state = read()
    local entity = resolve(observed)
    local x = entity and math.floor(GetEntityCoords(entity).x + 0.5) or 0
    TriggerServerEvent('control:sampled', sequence, state, generation, x, GetGameTimer())
end)
