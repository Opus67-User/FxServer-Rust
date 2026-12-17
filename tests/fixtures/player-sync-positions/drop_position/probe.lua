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

AddEventHandler('playerDropped', function()
    local row = sample('dropped', source)
    SetConvar('drop_position_result', row)
end)

AddEventHandler('playerLeftScope', function(data)
    sample('left-scope', data.player)
    print(('DROP-POSITION|observer|%s|%s'):format(data.player, data['for']))
end)
