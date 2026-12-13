CreateThread(function()
    while not NetworkIsSessionStarted() or not IsScreenFadedIn() do Wait(250) end
    TriggerServerEvent('qbprobe:ready')
end)
