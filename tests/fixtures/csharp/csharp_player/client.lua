RegisterNetEvent('csharp:hello', function(...)
    TriggerServerEvent('csharp:answer', select('#', ...), ...)
    TriggerServerEvent('csharp:unregistered', 1)
end)

CreateThread(function()
    while not NetworkIsPlayerActive(PlayerId()) or not DoesEntityExist(PlayerPedId()) do Wait(200) end
    Wait(3000)
    TriggerServerEvent('csharp:begin', 'text', 7, 1.5, {a = 1}, vector3(1, 2, 3))
end)
