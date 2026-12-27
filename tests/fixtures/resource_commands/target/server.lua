TriggerEvent('commands:record', 'load', GetInvokingResource())
AddEventHandler('onResourceStop', function(name)
    if name == GetCurrentResourceName() then TriggerEvent('commands:record', 'stop', GetResourceState(name)) end
end)
