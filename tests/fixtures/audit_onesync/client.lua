local function load(name)
    local model = GetHashKey(name)
    RequestModel(model)
    local deadline = GetGameTimer() + 10000
    while not HasModelLoaded(model) and GetGameTimer() < deadline do Wait(50) end
    assert(HasModelLoaded(model))
    return model
end

RegisterNetEvent('audit:create', function(index)
    local model = load('blista')
    local car = CreateVehicle(model, 195.0, -934.0, 100.0, 0.0, true, true)
    SetModelAsNoLongerNeeded(model)
    local id = NetworkGetNetworkIdFromEntity(car)
    Wait(1800)
    TriggerServerEvent('audit:created', index, id)
    Wait(350)
    if DoesEntityExist(car) then DeleteEntity(car) end
end)

RegisterNetEvent('audit:edges', function()
    local model = load('prop_roadcone02a')
    local ids = {}
    for i, offset in ipairs({{-6, 0}, {0, -6}, {6, 0}, {0, 6}, {0, 0}}) do
        local entity = CreateObjectNoOffset(model, 210.0 + offset[1], -932.0 + offset[2], 45.0, true, true, false)
        FreezeEntityPosition(entity, true)
        ids[i] = NetworkGetNetworkIdFromEntity(entity)
    end
    SetModelAsNoLongerNeeded(model)
    TriggerServerEvent('audit:objects', ids)
end)

CreateThread(function()
    while not IsScreenFadedIn() or not IsPlayerControlOn(PlayerId()) do Wait(250) end
    Wait(4500)
    TriggerServerEvent('audit:ready')
end)
