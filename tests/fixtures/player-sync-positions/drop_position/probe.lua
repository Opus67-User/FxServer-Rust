local function sample(stage, id)
    local ped = GetPlayerPed(id)
    local position = GetEntityCoords(ped)
    local row = ('%s|%s|%s|%.3f,%.3f,%.3f'):format(
        id, ped, tostring(not not DoesEntityExist(ped)), position.x, position.y, position.z)
    print(('DROP-POSITION|%s|%s'):format(stage, row))
    return row
end

RegisterCommand('drop_position', function(id)
    if id ~= 0 then sample('live', id) end
end, false)

RegisterCommand('drop_position_kick', function(caller, args)
    if caller == 0 and args[1] then DropPlayer(args[1], 'Position probe') end
end, true)

AddEventHandler('playerDropped', function(_, _, code)
    local row = sample('dropped', source)
    SetConvar('drop_position_result', row)
    SetConvar('drop_position_code', tostring(code))
end)

AddEventHandler('playerLeftScope', function(data)
    sample('left-scope', data.player)
    print(('DROP-POSITION|observer|%s|%s'):format(data.player, data['for']))
end)
