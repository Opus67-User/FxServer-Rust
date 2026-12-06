local function record(case, ...)
    local args = table.pack(...)
    local text = {}
    for i = 1, args.n do
        text[i] = (math.type(args[i]) or type(args[i])) .. ':' .. tostring(args[i])
    end
    print(('ADMIN|%s|%s'):format(case, table.concat(text, '|')))
end

RegisterCommand('admin_owned', function(source, args, raw)
    record('owned', source, #args, args[1], args[2], raw)
end, true)

RegisterCommand('admin_open', function(source, args, raw)
    record('open', source, #args, args[1], raw)
end, false)

RegisterCommand('admin_report', function(source, args)
    local player = args[2] or '1'
    local metadata
    for _, entry in ipairs(GetRegisteredCommands()) do
        if entry.name == 'admin_owned' then metadata = entry end
    end
    local owned = {}
    for _, entry in ipairs(GetResourceCommands('admin_owner')) do
        owned[#owned + 1] = entry.name
    end
    table.sort(owned)
    record('snapshot', args[1],
        IsAceAllowed('command.admin_report'),
        IsPrincipalAceAllowed('resource.admin_worker', 'command.admin_owned'),
        IsPrincipalAceAllowed('player.' .. player, 'command.admin_owned'),
        IsPlayerAceAllowed(player, 'command.admin_owned'),
        metadata and metadata.resource,
        metadata and metadata.arity,
        table.concat(owned, ','))
end, true)

AddEventHandler('onResourceStop', function(name)
    if name == GetCurrentResourceName() then
        record('owner-stop', name)
    end
end)
record('owner-ready')
