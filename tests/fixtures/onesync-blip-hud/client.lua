local createdBlip

local function findBlips(sprite, x, y)
    local handle = GetFirstBlipInfoId(sprite)
    local count, matched = 0, nil
    local seen = {}
    while DoesBlipExist(handle) and not seen[handle] do
        seen[handle] = true
        local position = GetBlipCoords(handle)
        if math.abs(position.x - x) < 0.25 and math.abs(position.y - y) < 0.25
            and GetBlipSprite(handle) == sprite then
            count, matched = count + 1, handle
        end
        handle = GetNextBlipInfoId(sprite)
    end
    return count, matched
end

RegisterNetEvent('blip_hud:observe', function(stage, x, y, firstSprite, nextSprite)
    print(('BLIP-HUD-TRACE|%s|receive'):format(stage))
    Wait(2000)
    local first, firstHandle = findBlips(firstSprite, x, y)
    local next, nextHandle = findBlips(nextSprite, x, y)
    if stage == 'create' then createdBlip = firstHandle end
    local handle = firstHandle or nextHandle
    local onMinimap = handle ~= nil and IsBlipOnMinimap(handle)
    local priorExists = createdBlip ~= nil and DoesBlipExist(createdBlip)
    print(('BLIP-HUD-TRACE|%s|%d|%d|%s|%s'):format(stage, first, next, onMinimap, priorExists))
    TriggerServerEvent('blip_hud:observed', stage, first, next, not not onMinimap, not not priorExists)
end)

CreateThread(function()
    local start = GetGameTimer()
    repeat
        local position = GetEntityCoords(PlayerPedId())
        if NetworkIsPlayerActive(PlayerId()) and IsScreenFadedIn()
            and math.abs(position.x - 195) < 30 and math.abs(position.y + 934) < 30 then
            TriggerServerEvent('blip_hud:ready')
            return
        end
        Wait(100)
    until GetGameTimer() - start >= 90000
    print('BLIP-HUD|spawn-timeout')
end)
