local queries = {
    {'camera', GetPlayerCameraRotation, 0x433c765d},
    {'focus', GetPlayerFocusPos, 0x586f80ff},
    {'voice', NetworkGetVoiceProximityOverrideForPlayer, 0xffeef513},
}

local protectionQueries = {
    {'invincible', GetPlayerInvincible, 0x680c90ee},
    {'max-armour', GetPlayerMaxArmour, 0x02a50657},
    {'max-health', GetPlayerMaxHealth, 0x8154e470},
    {'team', GetPlayerTeam, 0x9873e404},
}

local modifierQueries = {
    {'air-drag', GetAirDragMultiplierForPlayersVehicle, 0x62fc38d0},
    {'melee-damage', GetPlayerMeleeWeaponDamageModifier, 0x8689a825},
    {'weapon-damage', GetPlayerWeaponDamageModifier, 0x2a3d7cda},
    {'weapon-defense', GetPlayerWeaponDefenseModifier, 0xf1543251},
    {'weapon-defense-2', GetPlayerWeaponDefenseModifier_2, 0x986b65ff},
    {'super-jump', IsPlayerUsingSuperJump, 0xc7d2c20c, true},
    {'free-cam', IsPlayerInFreeCamMode, 0x1f14f2ac, true},
}

local function scalar(value)
    if math.type(value) == 'float' then
        return ('float:%08x'):format(string.unpack('<I4', string.pack('<f', value)))
    end
    return (math.type(value) or type(value)) .. ':' .. tostring(value)
end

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
    for _, query in ipairs(protectionQueries) do
        local native = query[2]
        local named = table.pack(native(player))
        local hashed = table.pack(Citizen.InvokeNative(query[3], player, Citizen.ResultAsInteger()))
        local implicit = table.pack(Citizen.InvokeNative(query[3], player))
        record(('PLAYER-SYNC|%s|%s|%d:%s|%d:%s|%d:%s'):format(
            stage, query[1], named.n, scalar(named[1]), hashed.n, scalar(hashed[1]),
            implicit.n, scalar(implicit[1])))
    end
    for _, query in ipairs(modifierQueries) do
        local native = query[2]
        local named = table.pack(native(player))
        local result = query[4] and Citizen.ResultAsInteger() or Citizen.ResultAsFloat()
        local hashed = table.pack(Citizen.InvokeNative(query[3], player, result))
        local implicit = table.pack(Citizen.InvokeNative(query[3], player))
        record(('PLAYER-SYNC|%s|%s|%d:%s|%d:%s|%d:%s'):format(
            stage, query[1], named.n, scalar(named[1]), hashed.n, scalar(hashed[1]),
            implicit.n, scalar(implicit[1])))
    end
    TriggerClientEvent('sync_pos:receipt', source, stage, rows)
    if stage == 'reset' then print('PLAYER-SYNC|done') end
end)

print('PLAYER-SYNC|ready')
