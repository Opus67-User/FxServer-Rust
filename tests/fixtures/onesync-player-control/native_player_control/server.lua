local cases = {
    { "SetPlayerControl", 0xD17AFCD8, { true, -101 }, { 2, 0x10203 } },
    { "SetPlayerInvincible", 0xDFB9A2A2, { true }, { 256 } },
    { "SetPlayerModel", 0x774A4C54, { "a_m_m_skater_01" }, { 0x81234567 } },
    { "SetPlayerWantedLevel", 0xB7A0914B, { 4, true }, { -2, 255 } },
    { "ClearPlayerWantedLevel", 0x54EA5BCC, {}, {} },
}

local function record(case, fn, ...)
    local result = table.pack(fn(...))
    local fields = { "PLAYER-CONTROL", case, tostring(result.n) }
    for index = 1, result.n do
        local value = result[index]
        fields[#fields + 1] = type(value) .. "=" .. tostring(value)
    end
    print(table.concat(fields, "|"))
end

local function run(phase, player)
    for _, row in ipairs(cases) do
        local name, hash, named, raw = table.unpack(row)
        record(phase .. ".named." .. name, _G[name], player, table.unpack(named))
        record(phase .. ".hash." .. name, Citizen.InvokeNative, hash, player, table.unpack(raw))
    end
    record(phase .. ".prefix", SetPlayerInvincible, "  +" .. player .. "suffix", 257)
    record(phase .. ".integer", Citizen.InvokeNative, 0xB7A0914B, player, 2, 1.0, Citizen.ResultAsInteger())
end

RegisterNetEvent("player_control:probe", function()
    local observer = tostring(source)
    local player
    for index = 0, GetNumPlayerIndices() - 1 do
        local candidate = GetPlayerFromIndex(index)
        if candidate ~= observer then
            player = candidate
            break
        end
    end
    assert(player, "missing admitted RPC target")
    run("missing", "60000")
    run("owned", player)
    TriggerClientEvent("player_control:target", source, tonumber(player))
    print("PLAYER-CONTROL|owned.complete")
end)

print("PLAYER-CONTROL|ready")
