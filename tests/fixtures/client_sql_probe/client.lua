RegisterNetEvent('dbprobe:result', function(answer)
    if answer == 42 then
        TriggerServerEvent('dbprobe:ack', answer)
    end
end)

CreateThread(function()
    while not NetworkIsSessionStarted() do Wait(250) end
    TriggerServerEvent('dbprobe:ready')
end)
