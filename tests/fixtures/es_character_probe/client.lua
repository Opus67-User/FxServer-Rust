RegisterNetEvent('esprobe:reload', function()
    Wait(500)
    TriggerServerEvent('esx:onPlayerJoined')
end)
