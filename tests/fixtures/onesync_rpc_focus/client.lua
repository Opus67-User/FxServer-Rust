CreateThread(function()
    while not NetworkIsSessionStarted() or PlayerPedId() == 0 do Wait(100) end
    Wait(3000)
    local first = GetPlayerServerId(PlayerId()) == 1
    FreezeEntityPosition(PlayerPedId(), true)
    SetEntityCoordsNoOffset(PlayerPedId(), first and 210.0 or 230.0, -938.0, first and 50.0 or 150.0, false, false, false)
    Wait(1500)
    TriggerServerEvent('focus:ready')
end)

RegisterNetEvent('focus:finish', function()
    SetEntityCoordsNoOffset(PlayerPedId(), 205.5, -938.0, 30.7, false, false, false)
    FreezeEntityPosition(PlayerPedId(), false)
end)
