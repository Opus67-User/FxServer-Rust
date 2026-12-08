local queries = {
    {'camera', GetPlayerCameraRotation, 0x433c765d},
    {'focus', GetPlayerFocusPos, 0x586f80ff},
    {'voice', NetworkGetVoiceProximityOverrideForPlayer, 0xffeef513},
}

local function value(vector)
    return ('%s:%.6f,%.6f,%.6f'):format(type(vector), vector.x + 0.0, vector.y + 0.0, vector.z + 0.0)
end

RegisterNetEvent('sync_pos:query', function(stage)
    local player = tostring(source)
    if stage == 'missing' then
        player = '65000'
    end
    local rows = {}
    local function record(row)
        rows[#rows + 1] = row
        print(row)
    end
    record(('PLAYER-SYNC|%s|player-ped|%s'):format(stage, tostring(GetPlayerPed(player) ~= 0)))
    for _, query in ipairs(queries) do
        local native = query[2]
        local named = table.pack(native(player))
        local hashed = table.pack(Citizen.InvokeNative(query[3], player, Citizen.ResultAsVector()))
        local implicit = Citizen.InvokeNative(query[3], player)
        record(('PLAYER-SYNC|%s|%s|%d:%s|%d:%s|%s:%s'):format(
            stage, query[1], named.n, value(named[1]), hashed.n, value(hashed[1]),
            type(implicit), tostring(implicit)))
    end
    TriggerClientEvent('sync_pos:receipt', source, stage, rows)
    if stage == 'reset' then print('PLAYER-SYNC|done') end
end)

print('PLAYER-SYNC|ready')
