local confirmed = 0
RegisterNetEvent('coordinate_probe:confirm', function(stage)
    confirmed = stage
end)

CreateThread(function()
    while not IsScreenFadedIn() or not IsPlayerControlOn(PlayerId()) do Wait(300) end
    Wait(5000)
    local ped = PlayerPedId()
    FreezeEntityPosition(ped, true)
    for stage, x in ipairs({195.0, 215.0}) do
        SetEntityCoordsNoOffset(ped, x, -934.0, 36.0, false, false, true)
        Wait(1000)
        for attempt = 1, 25 do
            local position = GetEntityCoords(ped)
            TriggerServerEvent('coordinate_probe:report', stage, position.x, position.y, position.z)
            if confirmed == stage then break end
            Wait(500)
        end
    end
    FreezeEntityPosition(ped, false)
    print('COORDS-LIVE|client-done|' .. tostring(confirmed))
end)
