local events, shots, changed, seen, nshooters = 0, 0, 0, 0, 0
local positions, shooters = {}, {}

RegisterNetEvent('load:input')
AddEventHandler('load:input', function(sequence, sent)
    local player = source
    local ped = GetPlayerPed(player)
    local x = ped ~= 0 and GetEntityCoords(ped).x or 0
    if positions[player] == nil then
        seen = seen + 1
    elseif positions[player] ~= x then
        changed = changed + 1
    end
    positions[player] = x
    events = events + 1
    TriggerClientEvent('load:out', player, sequence, sent, x)
end)

AddEventHandler('weaponDamageEvent', function(player)
    shots = shots + 1
    if not shooters[player] then
        nshooters = nshooters + 1
        shooters[player] = true
    end
end)

CreateThread(function()
    while true do
        Wait(1000)
        print(('TOTAL events=%d damage=%d changed=%d seen=%d shooters=%d'):format(
            events, shots, changed, seen, nshooters))
    end
end)
