RegisterNetEvent('chat:addMessage', function(message)
    if type(message) == 'table' and message.args and message.args[1] == 'Fixture' and message.args[2] == 'Chat delivery test' then
        TriggerServerEvent('chatprobe:ack')
    end
end)

CreateThread(function()
    while not NetworkIsSessionStarted() do Wait(200) end
    TriggerServerEvent('chatprobe:ready')
end)
