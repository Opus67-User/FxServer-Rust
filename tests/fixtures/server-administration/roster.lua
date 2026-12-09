local function playerVisible(id)
    local count = GetNumPlayerIndices()
    local visible = false
    for index = 0, count - 1 do
        if tostring(GetPlayerFromIndex(index)) == tostring(id) then visible = true end
    end
    return count, tostring(visible)
end

AddEventHandler('playerJoining', function(previous)
    local id = source
    local count, visible = playerVisible(id)
    print(('ROSTER|join|%s|%s|%d|%s|%s'):format(
        id, type(previous), count, visible, tostring(GetPlayerName(id) ~= nil)))
end)

AddEventHandler('playerDropped', function(reason, resource, code)
    local id = source
    local count, visible = playerVisible(id)
    print(('ROSTER|drop|%s|%d|%s|%s|%s|%d'):format(
        id, count, visible, tostring(GetPlayerName(id) ~= nil), resource, code) .. '|' .. reason)
end)

RegisterCommand('roster_after', function(_, args)
    local id = args[1]
    local count, visible = playerVisible(id)
    print(('ROSTER|after|%s|%d|%s|%s'):format(
        id, count, visible, tostring(GetPlayerName(id) ~= nil)))
end, false)

RegisterCommand('roster_remove', function(player, args)
    if player == 0 then DropPlayer(args[1], 'Roster comparison removal.') end
end, true)

RegisterCommand('roster_identifiers', function(player, args)
    if player ~= 0 then return end
    local id = args[1]
    local ip = GetPlayerIdentifierByType(id, 'ip')
    local count = GetNumPlayerIdentifiers(id)
    local hasIP = false
    for index = 0, count - 1 do
        if GetPlayerIdentifier(id, index) == 'ip:127.0.0.1' then hasIP = true end
    end
    print(('ROSTER|identifiers|%s|%s|%s|%s'):format(
        id, ip == 'ip:127.0.0.1', hasIP, count > 0))
end, true)

print('ROSTER|ready')
