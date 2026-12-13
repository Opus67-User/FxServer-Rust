local vehicle, object, target
local cone = GetHashKey('prop_roadcone02a')
local car = GetHashKey('blista')

CreateThread(function()
    while not IsScreenFadedIn() or not IsPlayerControlOn(PlayerId()) do Wait(300) end
    Wait(4500)
    TriggerServerEvent('replication:ready')
end)

RegisterNetEvent('replication:create', function()
    RequestModel(car)
    RequestModel(cone)
    local deadline = GetGameTimer() + 10000
    while not (HasModelLoaded(car) and HasModelLoaded(cone)) and GetGameTimer() < deadline do Wait(50) end
    assert(HasModelLoaded(car) and HasModelLoaded(cone))
    vehicle = CreateVehicle(car, 215.0, -936.0, 40.0, 0.0, true, true)
    object = CreateObjectNoOffset(cone, 215.0, -930.0, 41.0, true, true, false)
    FreezeEntityPosition(vehicle, true)
    FreezeEntityPosition(object, true)
    SetModelAsNoLongerNeeded(car)
    SetModelAsNoLongerNeeded(cone)
    SetPedIntoVehicle(PlayerPedId(), vehicle, -1)
    Wait(1000)
    TriggerServerEvent('replication:created', NetworkGetNetworkIdFromEntity(vehicle), NetworkGetNetworkIdFromEntity(object))
    while DoesEntityExist(object) do
        if target and NetworkHasControlOfEntity(object) then
            SetEntityCoordsNoOffset(object, target, -930.0 + math.sin(GetGameTimer() / 400.0) * 3, 41.0, false, false, false)
        end
        Wait(30)
    end
end)

RegisterNetEvent('replication:move', function(x, occupied)
    target = x
    SetEntityCoordsNoOffset(vehicle, x, -936.0, 40.0, false, false, false)
    if not occupied then
        ClearPedTasksImmediately(PlayerPedId())
        SetEntityCoordsNoOffset(PlayerPedId(), x + 20, -936.0, 33.0, false, false, false)
    end
end)

RegisterNetEvent('replication:park', function()
    SetEntityCoordsNoOffset(PlayerPedId(), 250.0, -936.0, 40.0, false, false, false)
    Wait(1500)
    RequestModel(cone)
    local deadline = GetGameTimer() + 10000
    while not HasModelLoaded(cone) and GetGameTimer() < deadline do Wait(50) end
    assert(HasModelLoaded(cone))
    local parked = CreateObjectNoOffset(cone, 198.0, -933.0, 40.0, true, true, false)
    FreezeEntityPosition(parked, true)
    SetModelAsNoLongerNeeded(cone)
    TriggerServerEvent('replication:parked', NetworkGetNetworkIdFromEntity(parked))
end)

RegisterNetEvent('replication:exit', function()
    target = nil
    FreezeEntityPosition(PlayerPedId(), true)
    SetEntityCoordsNoOffset(PlayerPedId(), 900.0, -936.0, 40.0, false, false, false)
end)

RegisterNetEvent('replication:observe', function(stage, id, moving)
    local function entity()
        if NetworkDoesEntityExistWithNetworkId(id) then return NetworkGetEntityFromNetworkId(id) end
    end
    if not moving then
        local e = entity()
        TriggerServerEvent('replication:report', stage, e ~= nil and DoesEntityExist(e)
            and GetEntityModel(e) == (stage == 'returned' and cone or car))
        return
    end
    local intervals, previous, last = {}, nil, nil
    local start = GetGameTimer()
    while GetGameTimer() - start < 5500 do
        local e = entity()
        if e and GetEntityModel(e) == cone then
            local y = GetEntityCoords(e).y
            if not previous or math.abs(y - previous) > 0.05 then
                local now = GetGameTimer()
                if last then intervals[#intervals + 1] = now - last end
                previous, last = y, now
            end
        end
        Wait(0)
    end
    table.sort(intervals)
    TriggerServerEvent('replication:report', stage, ('%d,%d'):format(#intervals, intervals[math.ceil(#intervals / 2)] or -1))
end)
RegisterNetEvent('replication:traceVehicle', function(id, driver)
    local prev
    local start = GetGameTimer()
    repeat
        local v = NetworkDoesEntityExistWithNetworkId(id) and NetworkGetEntityFromNetworkId(id)
        local state = 'absent'
        if v and DoesEntityExist(v) then
            local ped = PlayerPedId()
            state = ('%d,%d,%.1f,%.1f,%s,%d,%d,%s,%s'):format(
                v, NetworkGetNetworkIdFromEntity(v), GetEntityCoords(v).x, GetEntityCoords(ped).x,
                tostring(NetworkHasControlOfEntity(v)), NetworkGetEntityOwner(v), GetPedInVehicleSeat(v, -1),
                tostring(IsEntityPositionFrozen(v)), tostring(NetworkIsPlayerActive(GetPlayerFromServerId(driver))))
        end
        if prev ~= state then
            TriggerServerEvent('replication:sample', id, GetGameTimer() - start, state)
            prev = state
        end
        Wait(0)
    until GetGameTimer() - start > 24000
end)

RegisterNetEvent('replication:resetTrial', function()
    FreezeEntityPosition(PlayerPedId(), false)
    SetEntityCoordsNoOffset(PlayerPedId(), 215.0, -936.0, 33.0, false, false, false)
end)
