local open = {{195.0, -934.0, 31.0}, {203.0, -934.0, 31.0}}
local wall = {{301.0, -980.0, 36.8}, {308.0, -980.0, 36.8}}
local glass = {{306.0, -961.0, 36.8, 180.0}, {306.0, -966.0, 36.8, 0.0}}
local stages = {
    {'open', open, true, 10},
    {'concrete', wall, true, 0},
    {'disabled', wall, false, 10},
    {'enabled', wall, true, 0},
    {'glass', glass, true, 10},
    {'return', open, true, 10},
}
local current, reports

RegisterNetEvent('fogProbe:result', function(stage, present, streamed)
    if current and current[1] == stage then
        reports[tonumber(source)] = present == current[4] and streamed == current[4]
        print(('FOG|%s|peer=%s|ped=%s|object=%s'):format(stage, source, present, streamed))
    end
end)

local function check(players)
    for _, stage in ipairs(stages) do
        current, reports = stage, {}
        SetConvar('sv_enableFogOfWar', tostring(stage[3]))
        for i, id in ipairs(players) do
            TriggerClientEvent('fogProbe:move', id, table.unpack(stage[2][i]))
        end
        Wait(3500)
        for i, id in ipairs(players) do
            local ped = GetPlayerPed(tostring(id))
            local expected = vector3(table.unpack(stage[2][i], 1, 3))
            assert(ped ~= 0 and #(GetEntityCoords(ped) - expected) < 0.3, 'position mismatch')
            local other = players[3 - i]
            local object = NetworkGetNetworkIdFromEntity(GetPlayerPed(tostring(other)))
            assert(object > 0, 'missing network id')
            TriggerClientEvent('fogProbe:check', id, stage[1], other, object)
        end
        for i = 1, 100 do
            if reports[players[1]] ~= nil and reports[players[2]] ~= nil then break end
            Wait(100)
        end
        assert(reports[players[1]] and reports[players[2]], 'failed ' .. stage[1])
    end
end

RegisterCommand('fogtest', function(source)
    if source ~= 0 or current then return end
    local players = GetPlayers()
    if #players ~= 2 or GetConvar('sv_enableFogOfWar', '') ~= 'true' then
        print('FOG|requires two spawned players and sv_enableFogOfWar true')
        return
    end
    for i, id in ipairs(players) do players[i] = tonumber(id) end
    print('FOG|start')
    CreateThread(function()
        local ok, err = pcall(check, players)
        SetConvar('sv_enableFogOfWar', 'true')
        TriggerClientEvent('fogProbe:restore', -1)
        print(ok and 'FOG|done' or ('FOG|failure|' .. tostring(err)))
        current = nil
    end)
end, true)

print('FOG|ready')
