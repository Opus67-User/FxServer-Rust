local function allowed(who, name)
    return tostring(not not IsPrincipalAceAllowed(who, 'command.' .. name))
end

local function commands()
    local rows = {}
    for _, entry in ipairs(GetRegisteredCommands()) do
        local name = entry.name:lower()
        if name == 'owned' or name == 'mixed' or name == 'twice' then
            rows[#rows + 1] = entry.name .. '@' .. tostring(entry.resource)
        end
    end
    table.sort(rows)
    return table.concat(rows, ',')
end

local function snapshot(phase)
    local rows = {}
    for _, name in ipairs({'owned', 'locked', 'open', 'twice'}) do
        rows[#rows + 1] = name .. '=' .. allowed('builtin.everyone', name)
    end
    print(('command-owner %s %s first=%s second=%s list=%s'):format(phase, table.concat(rows, ' '),
        allowed('resource.command_first', 'owned'), allowed('resource.command_second', 'owned'), commands()))
end

RegisterCommand('observe', function(_, args) snapshot(args[1]) end, true)
RegisterCommand('twice', function() print('command-owner twice original') end, false)
RegisterCommand('twice', function() print('command-owner twice replacement') end, true)
RegisterCommand('Case', function() print('command-owner case original') end, false)
RegisterCommand('case', function() print('command-owner case lowercase') end, false)
print('command-owner ready')
