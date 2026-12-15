RegisterNetEvent('txcl:showAnnouncement',function() TriggerServerEvent('trace:received','countdown') end)
RegisterNetEvent('txcl:showWarning',function() TriggerServerEvent('trace:received','warning') end)
CreateThread(function()
    while not NetworkIsSessionStarted() do Wait(100) end
    Wait(3000)
    TriggerServerEvent('txsv:checkIfAdmin')
    TriggerServerEvent('trace:received','joined')
end)
