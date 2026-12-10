local marker = vector3(211.25, -923.75, 30.75)
local firstSprite, nextSprite = 280, 162
local stages = {'baseline', 'create', 'sprite', 'remove'}
local peers, observations = {}, {}
local stage = 0
local blip

local function advance()
    stage = stage + 1
    local name = stages[stage]
    if not name then
        print('BLIP-HUD|done')
        return
    end
    print(('BLIP-HUD-TRACE|%s|begin'):format(name))
    if name == 'create' then
        blip = AddBlipForCoord(marker)
        assert(type(blip) == 'number' and blip ~= 0)
        SetBlipSprite(blip, firstSprite)
    elseif name == 'sprite' then
        SetBlipSprite(blip, nextSprite)
    elseif name == 'remove' then
        RemoveBlip(blip)
    end
    print(('BLIP-HUD-TRACE|%s|observe'):format(name))
    observations = {}
    for _, player in ipairs(peers) do
        TriggerClientEvent('blip_hud:observe', player, name, marker.x, marker.y, firstSprite, nextSprite)
    end
end

RegisterNetEvent('blip_hud:ready', function()
    local player = tonumber(source)
    if not player or #peers == 2 or peers[1] == player then return end
    peers[#peers + 1] = player
    print(('BLIP-HUD|ready|%d'):format(#peers))
    if #peers == 2 then advance() end
end)

RegisterNetEvent('blip_hud:observed', function(name, first, next, minimap, prior)
    local player = tonumber(source)
    if not stages[stage] or name ~= stages[stage] or (player ~= peers[1] and player ~= peers[2])
        or observations[player] or type(first) ~= 'number' or type(next) ~= 'number'
        or type(minimap) ~= 'boolean' or type(prior) ~= 'boolean' then return end
    observations[player] = ('%d|%d|%s|%s'):format(first, next, minimap, prior)
    if observations[peers[1]] and observations[peers[2]] then
        for index, peer in ipairs(peers) do
            print(('BLIP-HUD|%s|%d|%s'):format(name, index, observations[peer]))
        end
        advance()
    end
end)

print('BLIP-HUD|armed')
