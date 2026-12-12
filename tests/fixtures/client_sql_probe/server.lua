local waiting = {}
RegisterNetEvent('dbprobe:ready', function()
    local player = tonumber(source)
    if not player or not GetPlayerName(player) or waiting[player] then return end
    waiting[player] = 'query'
    print('DBCLIENT|ready')
    local answer = MySQL.scalar.await('SELECT ? + 2', { 40 })
    assert(tonumber(answer) == 42)
    if waiting[player] ~= 'query' then return end
    waiting[player] = 'ack'
    print('DBCLIENT|query')
    TriggerClientEvent('dbprobe:result', player, tonumber(answer))
end)

RegisterNetEvent('dbprobe:ack', function(answer)
    local player = tonumber(source)
    if waiting[player] == 'ack' and answer == 42 then
        waiting[player] = 'done'
        print('DBCLIENT|done')
    end
end)

AddEventHandler('playerDropped', function()
    waiting[tonumber(source)] = nil
end)
