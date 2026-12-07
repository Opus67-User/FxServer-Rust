local confirmed = false
RegisterNetEvent('appearance_probe:confirm', function()
    confirmed = true
end)

CreateThread(function()
    while not IsScreenFadedIn() or not IsPlayerControlOn(PlayerId()) do Wait(300) end
    Wait(5000)
    local model = GetHashKey('blista')
    RequestModel(model)
    local deadline = GetGameTimer() + 10000
    while not HasModelLoaded(model) and GetGameTimer() < deadline do Wait(50) end
    if not HasModelLoaded(model) then error('Appearance fixture could not load model') end
    local car = CreateVehicle(model, 195.0, -934.0, 100.0, 0.0, true, true)
    SetModelAsNoLongerNeeded(model)
    if car == 0 then error('Appearance fixture could not create vehicle') end
    SetEntityHasGravity(car, false)
    SetEntityCollision(car, false, false)
    deadline = GetGameTimer() + 20000
    while not confirmed and GetGameTimer() < deadline do
        SetEntityVelocity(car, 0.5, 0.0, 0.0)
        SetVehicleColours(car, 17, 18)
        SetVehicleCustomPrimaryColour(car, 45, 67, 89)
        SetVehicleNumberPlateText(car, 'C0D3X')
        SetVehicleDirtLevel(car, 5.0)
        SetVehicleWindowTint(car, 2)
        local id = NetworkGetNetworkIdFromEntity(car)
        if id ~= 0 then TriggerServerEvent('appearance_probe:report', id) end
        Wait(300)
    end
    DeleteEntity(car)
    print('APPEARANCE-LIVE|client-done|' .. tostring(confirmed))
end)
