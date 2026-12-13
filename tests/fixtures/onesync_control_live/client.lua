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

RegisterNetEvent('control:inspect', function(tag, id)
    local entity = resolve(id)
    local state = 'absent'
    if entity then
        local owner = NetworkGetEntityOwner(entity)
        state = ('%s/%d/%d/%s'):format(tostring(control(entity)), owner == -1 and -1 or GetPlayerServerId(owner),
            math.floor(GetEntityCoords(entity).x + 0.5), tostring(Entity(entity).state.probe))
    end
    TriggerServerEvent('control:view', tag, state)
end)
