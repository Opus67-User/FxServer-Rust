local confirmed = false
RegisterNetEvent('flags_probe:confirm', function()
    confirmed = true
end)

CreateThread(function()
    while not IsScreenFadedIn() or not IsPlayerControlOn(PlayerId()) do Wait(300) end
    Wait(5000)
    local model = GetHashKey('blista')
    RequestModel(model)
    local deadline = GetGameTimer() + 10000
    while not HasModelLoaded(model) and GetGameTimer() < deadline do Wait(50) end
    if not HasModelLoaded(model) then error('Flags fixture could not load model') end
    local car = CreateVehicle(model, 195.0, -934.0, 100.0, 0.0, true, true)
    SetModelAsNoLongerNeeded(model)
    if car == 0 then error('Flags fixture could not create vehicle') end
    SetEntityHasGravity(car, false)
    SetEntityVelocity(car, 0.0, 1.0, 0.0)
    Wait(1800)
    deadline = GetGameTimer() + 20000
    while not confirmed and GetGameTimer() < deadline do
        SetEntityVisible(car, true, false)
        SetEntityCollision(car, false, false)
        FreezeEntityPosition(car, true)
        SetVehicleEngineOn(car, true, true, false)
        SetVehicleHandbrake(car, true)
        SetVehRadioStation(car, 'RADIO_01_CLASS_ROCK')
        local id = NetworkGetNetworkIdFromEntity(car)
        if id ~= 0 then TriggerServerEvent('flags_probe:report', id) end
        Wait(300)
    end
    DeleteEntity(car)
    print('FLAGS-LIVE|client-done|' .. tostring(confirmed))
end)
