local confirmed = false
RegisterNetEvent('detail_probe:confirm', function()
    confirmed = true
end)

CreateThread(function()
    while not IsScreenFadedIn() or not IsPlayerControlOn(PlayerId()) do Wait(300) end
    Wait(5000)
    local model = GetHashKey('blista')
    RequestModel(model)
    local deadline = GetGameTimer() + 10000
    while not HasModelLoaded(model) and GetGameTimer() < deadline do Wait(50) end
    if not HasModelLoaded(model) then error('Vehicle detail fixture could not load model') end
    local car = CreateVehicle(model, 195.0, -934.0, 100.0, 0.0, true, true)
    SetModelAsNoLongerNeeded(model)
    if car == 0 then error('Vehicle detail fixture could not create vehicle') end
    local ped = PlayerPedId()
    SetEntityHasGravity(car, false)
    SetEntityCollision(car, false, false)
    SetPedIntoVehicle(ped, car, -1)
    SetVehicleEngineOn(car, true, true, false)
    SetVehicleEngineHealth(car, 650.0)
    Wait(2500)
    SetVehicleFixed(car)
    SetVehicleHasBeenOwnedByPlayer(car, true)
    SetVehicleModKit(car, 0)
    SetVehicleNeonLightsColour(car, 151, 5, 37)
    SetVehicleNeonLightEnabled(car, 0, true)
    deadline = GetGameTimer() + 24000
    local next_report = 0
    while not confirmed and GetGameTimer() < deadline do
        SetVehicleSteeringAngle(car, 15.0)
        SetEntityVelocity(car, 0.5, 0.0, 0.0)
        if GetGameTimer() >= next_report then
            local id = NetworkGetNetworkIdFromEntity(car)
            if id ~= 0 then TriggerServerEvent('detail_probe:report', id) end
            next_report = GetGameTimer() + 137
        end
        Wait(0)
    end
    DeleteEntity(car)
    print('DETAIL-LIVE|client-done|' .. tostring(confirmed))
end)
