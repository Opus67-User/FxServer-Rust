local confirmed = false
RegisterNetEvent('doors_probe:confirm', function()
    confirmed = true
end)

CreateThread(function()
    while not IsScreenFadedIn() or not IsPlayerControlOn(PlayerId()) do Wait(300) end
    Wait(5000)
    local model = GetHashKey('police')
    RequestModel(model)
    local deadline = GetGameTimer() + 10000
    while not HasModelLoaded(model) and GetGameTimer() < deadline do Wait(50) end
    if not HasModelLoaded(model) then error('Door fixture could not load model') end
    local car = CreateVehicle(model, 195.0, -934.0, 100.0, 0.0, true, true)
    SetModelAsNoLongerNeeded(model)
    if car == 0 then error('Door fixture could not create vehicle') end
    SetEntityHasGravity(car, false)
    SetEntityCollision(car, false, false)
    deadline = GetGameTimer() + 20000
    while not confirmed and GetGameTimer() < deadline do
        SetEntityVelocity(car, 0.5, 0.0, 0.0)
        SetVehicleDoorOpen(car, 0, false, true)
        SetVehicleDoorsLocked(car, 2)
        SetVehicleDoorsLockedForAllPlayers(car, true)
        SetVehicleSiren(car, true)
        local id = NetworkGetNetworkIdFromEntity(car)
        if id ~= 0 then TriggerServerEvent('doors_probe:report', id) end
        Wait(300)
    end
    DeleteEntity(car)
    print('DOORS-LIVE|client-done|' .. tostring(confirmed))
end)
