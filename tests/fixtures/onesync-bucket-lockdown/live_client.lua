RegisterNetEvent('lockdown_probe:create', function(stage)
    CreateThread(function()
        local model = GetHashKey('blista')
        RequestModel(model)
        local deadline = GetGameTimer() + 10000
        while not HasModelLoaded(model) and GetGameTimer() < deadline do Wait(50) end
        if not HasModelLoaded(model) then error('Lockdown fixture could not load model') end
        local car = CreateVehicle(model, 195.0, -934.0, 100.0, 0.0, true, true)
        SetModelAsNoLongerNeeded(model)
        local id = 0
        deadline = GetGameTimer() + 1500
        while DoesEntityExist(car) and id == 0 and GetGameTimer() < deadline do
            id = NetworkGetNetworkIdFromEntity(car)
            Wait(50)
        end
        Wait(1200)
        TriggerServerEvent('lockdown_probe:result', stage, id)
        Wait(400)
        if DoesEntityExist(car) then DeleteEntity(car) end
    end)
end)

CreateThread(function()
    while not IsScreenFadedIn() or not IsPlayerControlOn(PlayerId()) do Wait(300) end
    Wait(5000)
    TriggerServerEvent('lockdown_probe:ready')
end)
