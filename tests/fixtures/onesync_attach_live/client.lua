local function loadModel(name)
    local hash = GetHashKey(name)
    RequestModel(hash)
    local deadline = GetGameTimer() + 10000
    while not HasModelLoaded(hash) do
        assert(GetGameTimer() < deadline, name)
        Wait(50)
    end
    return hash
end

CreateThread(function()
    while not IsScreenFadedIn() or not IsPlayerControlOn(PlayerId()) do Wait(300) end
    Wait(3000)
    TriggerServerEvent('link:ready')
end)

local parent, child, pickup
local function translate(entity, x)
    SetEntityCoordsNoOffset(entity, x, -928.0, 45.0, false, false, true)
end

RegisterNetEvent('link:step', function(stage)
    if stage == 'base' then
        local car = loadModel('blista')
        local cone = loadModel('prop_roadcone02a')
        parent = CreateVehicle(car, 202.0, -928.0, 45.0, 0.0, true, true)
        child = CreateObjectNoOffset(cone, 209.0, -928.0, 45.0, true, true, false)
        for _, entity in ipairs({parent, child}) do
            FreezeEntityPosition(entity, true)
            SetEntityCollision(entity, false, false)
        end
        SetModelAsNoLongerNeeded(car)
        SetModelAsNoLongerNeeded(cone)
        TriggerServerEvent('link:pair', NetworkGetNetworkIdFromEntity(parent), NetworkGetNetworkIdFromEntity(child))
    elseif stage == 'attach' then
        FreezeEntityPosition(child, false)
        AttachEntityToEntity(child, parent, -1, 7.0, 0.0, 0.0, 0.0, 0.0, 0.0, false, false, false, false, 2, true)
    elseif stage == 'move' or stage == 'return' then
        translate(parent, 220.0)
    elseif stage == 'rotate' then
        SetEntityHeading(parent, 90.0)
    elseif stage == 'restore' then
        SetEntityHeading(parent, 0.0)
    elseif stage == 'away' or stage == 'independent' then
        translate(parent, 202.0)
    elseif stage == 'detach' then
        DetachEntity(child, true, false)
        FreezeEntityPosition(child, true)
        translate(child, 227.0)
    elseif stage == 'placement' then
        local model = loadModel('prop_ld_health_pack')
        pickup = CreatePickup(GetHashKey('PICKUP_HEALTH_STANDARD'), 204.0, -938.0, 31.0, 0, 1, true, model)
        SetModelAsNoLongerNeeded(model)
    elseif stage == 'finish' and pickup and DoesPickupExist(pickup) then
        RemovePickup(pickup)
    end
    TriggerServerEvent('link:stepped', stage)
end)

RegisterNetEvent('link:inspect', function(stage, a, b)
    local function entity(id)
        if NetworkDoesEntityExistWithNetworkId(id) then return NetworkGetEntityFromNetworkId(id) end
    end
    local x, y = entity(a), entity(b)
    local view = 'absent'
    if x and y then
        local p = GetEntityCoords(y)
        view = ('%d/%d/%d/%s'):format(math.floor(GetEntityCoords(x).x + 0.5), math.floor(p.x + 0.5),
            math.floor(p.y + 0.5), tostring(GetEntityAttachedTo(y) == x))
    end
    TriggerServerEvent('link:view', stage, view)
end)
