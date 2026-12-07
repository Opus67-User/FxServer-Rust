local confirmed = false
RegisterNetEvent('health_probe:confirm', function()
    confirmed = true
end)

CreateThread(function()
    while not IsScreenFadedIn() or not IsPlayerControlOn(PlayerId()) do Wait(300) end
    Wait(5000)
    local model = GetHashKey('blista')
    RequestModel(model)
    local deadline = GetGameTimer() + 10000
    while not HasModelLoaded(model) and GetGameTimer() < deadline do Wait(50) end
    if not HasModelLoaded(model) then error('Health fixture could not load model') end
    local car = CreateVehicle(model, 195.0, -934.0, 100.0, 0.0, true, true)
    SetModelAsNoLongerNeeded(model)
    if car == 0 then error('Health fixture could not create vehicle') end
    SetEntityHasGravity(car, false)
    SetEntityCollision(car, false, false)
    deadline = GetGameTimer() + 20000
    while not confirmed and GetGameTimer() < deadline do
        local ped = PlayerPedId()
        SetPedMaxHealth(ped, 250)
        SetEntityHealth(ped, 180)
        SetPedArmour(ped, 40)
        SetEntityVelocity(car, 0.5, 0.0, 0.0)
        SetVehicleEngineHealth(car, 650.0)
        SetVehiclePetrolTankHealth(car, 700.0)
        SetVehicleBodyHealth(car, 850.0)
        if not IsVehicleTyreBurst(car, 0, false) then SetVehicleTyreBurst(car, 0, false, 1000.0) end
        local id = NetworkGetNetworkIdFromEntity(car)
        if id ~= 0 then TriggerServerEvent('health_probe:report', id) end
        Wait(300)
    end
    DeleteEntity(car)
    print('HEALTH-LIVE|client-done|' .. tostring(confirmed))
end)
