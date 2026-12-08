local spawnX, spawnY, spawnZ, heading = 195.17, -933.77, 30.69, 144.0
local model = GetHashKey('a_m_y_business_03')

local function waitUntil(timeout, predicate)
    local start = GetGameTimer()
    repeat
        if predicate() then
            return true
        end
        Wait(0)
    until GetGameTimer() - start >= timeout
    return false
end

local function observeRemotePlayers(localServerId)
    local observedPeds = {}

    while true do
        local localPlayer = PlayerId()
        local visiblePeds = {}
        for _, player in ipairs(GetActivePlayers()) do
            if player ~= localPlayer then
                local serverId = GetPlayerServerId(player)
                local ped = GetPlayerPed(player)
                if serverId > 0 and serverId ~= localServerId and DoesEntityExist(ped)
                    and not IsEntityDead(ped) and IsEntityVisible(ped) then
                    visiblePeds[serverId] = ped
                    if observedPeds[serverId] ~= ped then
                        print(('[FxServer-Rust] Player %d observed remote player %d'):format(localServerId, serverId))
                    end
                end
            end
        end
        observedPeds = visiblePeds
        Wait(1000)
    end
end

CreateThread(function()
    print('[FxServer-Rust] Waiting for the local network player')
    local player = PlayerId()
    local serverId = GetPlayerServerId(player)
    while serverId <= 0 or not NetworkIsPlayerActive(player) or not DoesEntityExist(PlayerPedId()) do
        Wait(100)
        player = PlayerId()
        serverId = GetPlayerServerId(player)
    end

    local slot = (serverId - 1) % 128
    local x = spawnX + (slot % 8) * 3.5
    local y = spawnY - (slot // 8) * 3.5
    local z = spawnZ

    RequestModel(model)
    if not waitUntil(10000, function() return HasModelLoaded(model) end) then
        SetModelAsNoLongerNeeded(model)
        print('[FxServer-Rust] Spawn model did not load')
        return
    end

    SetPlayerControl(player, false, 0)
    SetPlayerModel(player, model)
    SetModelAsNoLongerNeeded(model)
    NetworkResurrectLocalPlayer(x, y, z, heading, 0, false)

    local ped = PlayerPedId()
    FreezeEntityPosition(ped, true)
    SetEntityCoordsNoOffset(ped, x, y, z, false, false, true)
    SetEntityHeading(ped, heading)
    SetEntityCollision(ped, true, true)
    SetEntityVisible(ped, true, false)
    SetEntityInvincible(ped, false)

    local collisionLoaded = waitUntil(10000, function()
        RequestCollisionAtCoord(x, y, z)
        return HasCollisionLoadedAroundEntity(ped)
    end)

    ShutdownLoadingScreen()
    ShutdownLoadingScreenNui()
    FreezeEntityPosition(ped, false)
    SetPlayerControl(player, true, 0)
    DoScreenFadeIn(500)

    if collisionLoaded and waitUntil(3000, function()
        local position = GetEntityCoords(ped)
        local dx, dy, dz = position.x - x, position.y - y, position.z - z
        return dx * dx + dy * dy + dz * dz < 25
            and not IsEntityDead(ped) and IsEntityVisible(ped)
            and IsPlayerControlOn(player) and IsScreenFadedIn()
    end) then
        print(('[FxServer-Rust] Local player spawned at Legion Square (server ID %d)'):format(serverId))
        observeRemotePlayers(serverId)
    else
        print('[FxServer-Rust] Local player spawn could not be verified')
    end
end)
