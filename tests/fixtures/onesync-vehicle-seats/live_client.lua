local confirmed = 0
RegisterNetEvent('seats_probe:confirm', function(stage)
    confirmed = stage
end)

CreateThread(function()
    while not IsScreenFadedIn() or not IsPlayerControlOn(PlayerId()) do Wait(300) end
    Wait(5000)
    local model = GetHashKey('blista')
    RequestModel(model)
    local deadline = GetGameTimer() + 10000
    while not HasModelLoaded(model) and GetGameTimer() < deadline do Wait(50) end
    if not HasModelLoaded(model) then error('Seat fixture could not load model') end
    local car = CreateVehicle(model, 200.0, -934.0, 31.0, 0.0, true, true)
    SetModelAsNoLongerNeeded(model)
    if car == 0 then error('Seat fixture could not create vehicle') end
    local ped = PlayerPedId()
    SetPedIntoVehicle(ped, car, -1)
    for stage = 1, 2 do
        deadline = GetGameTimer() + 15000
        while confirmed < stage and GetGameTimer() < deadline do
            local id = NetworkGetNetworkIdFromEntity(car)
            if id ~= 0 then TriggerServerEvent('seats_probe:report', stage, id) end
            Wait(300)
        end
        if stage == 1 and confirmed == stage then
            TaskLeaveVehicle(ped, car, 16)
        elseif confirmed < stage then
            break
        end
    end
    DeleteEntity(car)
    print('SEATS-LIVE|client-done|' .. tostring(confirmed))
end)
