local function report(case, ...)
    local result = {}
    for i = 1, select('#', ...) do
        local value = select(i, ...)
        result[i] = type(value) .. ':' .. tostring(value)
    end
    print('PLAYER-ADMIN|' .. case .. '|' .. table.concat(result, '|'))
end

local function check(case, callback, ...)
    report(case, callback(...))
end

local function command(name, callback)
    RegisterCommand(name, function(player, args)
        Citizen.CreateThread(function()
            callback(player, args)
        end)
    end, false)
end

AddEventHandler('playerConnecting', function(name)
    local player = source
    report('connecting-before', name, GetPlayerName(player))
    check('connecting-drop', DropPlayer, player, 'Too early')
    check('connecting-rename', SetPlayerName, player, 'Pending Probe')
    report('connecting-after', GetPlayerName(player))
end)

AddEventHandler('onPlayerNameChanged', function(oldName, newName, resource)
    report('rename-event', type(source), oldName, newName, resource)
end)

AddEventHandler('playerDropped', function(reason, resource, code)
    if resource == 'player_admin_probe' then
        local player = source
        report('drop-event', type(player), reason, resource, code, GetPlayerName(player))
        if reason == 'Named reason' then
            check('drop-reentrant', DropPlayer, player, 'Duplicate')
        end
    end
end)

command('player_admin_rename', function(_, args)
    local player = args[1]
    check('rename-missing', SetPlayerName, '65000', nil)
    check('rename-empty', SetPlayerName, player, '')
    check('rename-identical', SetPlayerName, player, 'Pending Probe')
    check('rename-long', SetPlayerName, player, string.rep('x', 199) .. 'é')
    local longName = GetPlayerName(player)
    report('rename-long-read', #longName, longName:sub(-3) == '�')
    check('rename-invalid', SetPlayerName, player, 'A' .. string.char(0xed, 0xa0, 0x80) .. 'B')
    local invalidName = GetPlayerName(player)
    report('rename-invalid-read', #invalidName, invalidName == 'A�B')
    check('rename-named', SetPlayerName, player, setmetatable({}, {
        __tostring = function() return 'Named Probe\0discarded' end,
    }))
    report('rename-named-read', GetPlayerName(player))
    check('rename-hash', Citizen.InvokeNative, 0xd9857112, player, 'Hash Probe')
    report('rename-hash-read', GetPlayerName(player))
end)

command('player_admin_drop', function(_, args)
    local player = args[1]
    check('drop-missing', DropPlayer, '65000', nil)
    check('drop-named', DropPlayer, player, 'Named reason\0discarded')
    report('drop-after', DoesPlayerExist(player), GetPlayerName(player))
end)

command('player_admin_drop_self', function(player)
    check('drop-hash', Citizen.InvokeNative, 0xba0613e1, tostring(player), '')
    report('done', DoesPlayerExist(player))
end)

print('PLAYER-ADMIN|ready|')
