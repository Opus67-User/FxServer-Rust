local model = GetHashKey('blista')

local function waitUntil(check, milliseconds)
    local startedAt = GetGameTimer()
    repeat
        if check() then return true end
        Wait(100)
    until GetGameTimer() - startedAt >= milliseconds
    return false
end

local function visible(id)
    if not NetworkDoesEntityExistWithNetworkId(id) then return false end
    local vehicle = NetworkGetEntityFromNetworkId(id)
    return vehicle ~= 0 and DoesEntityExist(vehicle) and GetEntityModel(vehicle) == model
end

CreateThread(function()
    if waitUntil(function()
        local coords = GetEntityCoords(PlayerPedId())
        return NetworkIsPlayerActive(PlayerId()) and IsScreenFadedIn()
            and math.abs(coords.x - 195) < 30 and math.abs(coords.y + 934) < 30
    end, 90000) then
        TriggerServerEvent('orphanProbe:ready')
    end
end)

RegisterNetEvent('orphanProbe:create', function(occupied)
    RequestModel(model)
    if not waitUntil(function() return HasModelLoaded(model) end, 10000) then return end
    local cars = {}
    for index = 1, 3 do
        cars[index] = CreateVehicle(model, 202.0 + index * 3.0, -936.0, 30.1, 150.0, true, true)
    end
    SetModelAsNoLongerNeeded(model)
    if occupied then
        SetPedIntoVehicle(PlayerPedId(), cars[1], -1)
    end
    local ids = {}
    if waitUntil(function()
        for index, car in ipairs(cars) do
            if not NetworkGetEntityIsNetworked(car) then return false end
            ids[index] = NetworkGetNetworkIdFromEntity(car)
            if ids[index] == 0 then return false end
        end
        return true
    end, 15000) then
        TriggerServerEvent('orphanProbe:created', table.unpack(ids))
    end
end)

RegisterNetEvent('orphanProbe:observe', function(occupied, first, second, third)
    waitUntil(function() return visible(first) and visible(second) and visible(third) end, 25000)
    if occupied and visible(first) then
        SetPedIntoVehicle(PlayerPedId(), NetworkGetEntityFromNetworkId(first), 0)
    end
    TriggerServerEvent('orphanProbe:before', visible(first), visible(second), visible(third))
end)

RegisterNetEvent('orphanProbe:after', function(first, second, third)
    local firstVisible = visible(first)
    local seated = firstVisible and GetVehiclePedIsIn(PlayerPedId(), false) == NetworkGetEntityFromNetworkId(first)
    TriggerServerEvent('orphanProbe:observed', firstVisible, visible(second), visible(third), seated)
end)
