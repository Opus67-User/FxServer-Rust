local own = GetCurrentResourceName()

AddConvarChangeListener('probe_*', function(name, old)
    print(('CONVAR-LIVE|listener|%s|%s|%d|%s'):format(
        own, name, GetConvarInt(name, -1), old))
end)

RegisterCommand(own .. '_read', function(_, args)
    print(('CONVAR-LIVE|read|%s|%s|%d|%d|%s'):format(
        own, args[1], GetConvarInt('probe_public', -1), GetConvarInt('probe_hidden', -1),
        GetConvar('probe_hidden', 'unavailable')))
end, true)

RegisterCommand(own .. '_hidden', function(_, args)
    SetConvar('probe_hidden', args[1])
    print(('CONVAR-LIVE|write|%s|%s'):format(own, args[1]))
end, true)

RegisterCommand(own .. '_replicate', function(_, args)
    if args[2] == 'hash' then
        Citizen.InvokeNative(0xF292858C, 'probe_public', args[1])
    else
        SetConvarReplicated('probe_public', args[1])
    end
    print(('CONVAR-LIVE|replicate|%s|%s'):format(own, args[1]))
end, true)

RegisterCommand(own .. '_server_info', function(_, args)
    SetConvarServerInfo('probe_info_named', args[1])
    print(('CONVAR-LIVE|server-info|%s|%d'):format(own, GetConvarInt('probe_info_named', -1)))
end, true)

AddEventHandler('onResourceStop', function(name)
    if name == own then print('CONVAR-LIVE|stop|' .. own) end
end)

print(('CONVAR-LIVE|ready|%s|%d'):format(own, GetConvarInt('probe_public', -1)))
