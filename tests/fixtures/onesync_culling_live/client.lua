local model = GetHashKey('blista')

local function waitUntil(check, milliseconds)
    local startedAt = GetGameTimer()
    repeat
        if check() then return true end
        Wait(100)
    until GetGameTimer() - startedAt >= milliseconds
    return false
end

CreateThread(function()
    if waitUntil(function()
        local coords = GetEntityCoords(PlayerPedId())
        return NetworkIsPlayerActive(PlayerId()) and IsScreenFadedIn()
            and math.abs(coords.x - 195) < 30 and math.abs(coords.y + 934) < 30
    end, 90000) then
        TriggerServerEvent('cullingProbe:ready')
    end
end)

RegisterNetEvent('cullingProbe:create', function()
    RequestModel(model)
    if not waitUntil(function() return HasModelLoaded(model) end, 10000) then return end
    SetEntityCoordsNoOffset(PlayerPedId(), 223.0, -936.0, 31.0, false, false, false)
    local vehicle = CreateVehicle(model, 220.0, -936.0, 30.1, 150.0, true, true)
    SetModelAsNoLongerNeeded(model)
    if waitUntil(function()
        return NetworkGetEntityIsNetworked(vehicle) and NetworkGetNetworkIdFromEntity(vehicle) ~= 0
    end, 10000) then
        local id = NetworkGetNetworkIdFromEntity(vehicle)
        SetNetworkIdCanMigrate(id, false)
        TriggerServerEvent('cullingProbe:created', id)
    end
end)

RegisterNetEvent('cullingProbe:move', function(id, x)
    if not NetworkDoesEntityExistWithNetworkId(id) then return end
    local vehicle = NetworkGetEntityFromNetworkId(id)
    SetEntityCoordsNoOffset(PlayerPedId(), x + 3.0, -936.0, 33.0, false, false, false)
    SetEntityCoordsNoOffset(vehicle, x, -936.0, 33.0, false, false, false)
end)

RegisterNetEvent('cullingProbe:observe', function(stage, id, expected)
    Wait(2000)
    local function visible()
        if not NetworkDoesEntityExistWithNetworkId(id) then return false end
        local vehicle = NetworkGetEntityFromNetworkId(id)
        return vehicle ~= 0 and DoesEntityExist(vehicle) and GetEntityModel(vehicle) == model
    end
    waitUntil(function() return visible() == expected end, 18000)
    TriggerServerEvent('cullingProbe:observed', stage, visible())
end)
