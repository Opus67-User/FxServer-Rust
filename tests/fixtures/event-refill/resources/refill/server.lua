local received = {}

RegisterNetEvent('refill:input', function(sequence)
    local player = tonumber(source)
    received[player] = received[player] or {}
    table.insert(received[player], sequence)
end)

RegisterCommand('refill_report', function(player)
    TriggerClientEvent('refill:result', player, player, received[player] or {})
end, false)

AddEventHandler('playerDropped', function()
    received[tonumber(source)] = nil
end)
