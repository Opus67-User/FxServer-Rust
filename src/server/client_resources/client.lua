local blips, tracked, polling = {}, {}, false
local FOG_INTERVAL = 50
local fog

local function remove(entry)
    if entry and entry.blip and DoesBlipExist(entry.blip) then
        RemoveBlip(entry.blip)
    end
end

local function attach(entry)
    if not NetworkDoesEntityExistWithNetworkId(entry.net) then return end
    local entity = NetworkGetEntityFromNetworkId(entry.net)
    if entity ~= 0 and DoesEntityExist(entity) then
        entry.blip = AddBlipForEntity(entity)
        if entry.sprite then SetBlipSprite(entry.blip, entry.sprite) end
    end
end

local function pollTracked()
    while next(tracked) do
        Wait(500)
        for _, entry in pairs(tracked) do
            if not entry.blip or not DoesBlipExist(entry.blip) then
                attach(entry)
            end
        end
    end
    polling = false
end

RegisterNetEvent('rust_client:blip', function(token, operation, value)
    if tonumber(source) ~= 65535 then return end
    local entry = blips[token]
    if operation == 'remove' then
        blips[token], tracked[token] = nil, nil
        remove(entry)
    elseif operation == 'sprite' then
        if entry then
            entry.sprite = value
            if entry.blip then SetBlipSprite(entry.blip, value) end
        end
    elseif not entry then
        entry = {}
        if operation == 'coord' then
            entry.blip = AddBlipForCoord(table.unpack(value))
        elseif operation == 'area' then
            entry.blip = AddBlipForArea(table.unpack(value))
        elseif operation == 'radius' then
            entry.blip = AddBlipForRadius(table.unpack(value))
        elseif operation == 'entity' then
            entry.net = value
            attach(entry)
            tracked[token] = entry
            if not polling then
                polling = true
                CreateThread(pollTracked)
            end
        else
            return
        end
        blips[token] = entry
    end
end)

local function findNewPeds(session, now)
    local active = GetNumberOfPlayers()
    local elapsed = now - session.scanned
    if session.count == active and elapsed >= 0 and elapsed < 100 then return end
    session.count, session.scanned = active, now
    local me, previous, seen = PlayerId(), session.seen, {}
    session.seen = seen
    for _, player in ipairs(GetActivePlayers()) do
        if player ~= me then
            local ped = GetPlayerPed(player)
            seen[player] = ped
            if previous[player] ~= ped then
                session.pending[player] = now
            end
        end
    end
end

local function showNewPeds(session, now)
    local seen, pending = session.seen, session.pending
    for player, start in pairs(pending) do
        if not seen[player] or now < start or now - start >= 500 then
            pending[player] = nil
        else
            local ped = GetPlayerPed(player)
            if ped ~= 0 and DoesEntityExist(ped) then
                if seen[player] ~= ped then
                    seen[player], pending[player] = ped, now
                end
                local alpha = GetEntityAlpha(ped)
                if alpha > 0 and alpha < 255 and IsEntityVisible(ped)
                    and not NetworkIsEntityFading(ped) and not NetworkIsPlayerFading(player) then
                    SetEntityAlpha(ped, 255, false)
                end
            else
                seen[player] = 0
            end
        end
    end
end

local function reportCamera(session, now)
    local ped = PlayerPedId()
    local car = GetVehiclePedIsIn(ped, false)
    if car ~= 0 and not NetworkGetEntityIsNetworked(car) then return end
    local vehicle = car == 0 and -1 or NetworkGetNetworkIdFromEntity(car)
    local offset = GetFinalRenderedCamCoord() - GetEntityCoords(car == 0 and ped or car)
    local elapsed = now - session.sent
    if not session.offset or vehicle ~= session.vehicle or elapsed < 0 or elapsed >= 250
        or #(offset - session.offset) >= 0.1 then
        TriggerServerEvent('rust_client:camera', vehicle, offset.x, offset.y, offset.z)
        session.offset, session.vehicle, session.sent = offset, vehicle, now
    end
end

local function reportShots(session, now)
    local ped = PlayerPedId()
    local _, weapon = GetCurrentPedWeapon(ped, true)
    local _, clip = GetAmmoInClip(ped, weapon)
    if weapon == session.weapon and clip and session.clip and clip < session.clip
        and now - session.shot >= 200 then
        TriggerServerEvent('rust_client:shot')
        session.shot = now
    end
    session.weapon, session.clip = weapon, clip
end

local function followFog(session)
    while fog == session do
        local now = GetGameTimer()
        local elapsed = now - session.checked
        if elapsed < 0 or elapsed >= FOG_INTERVAL then
            session.checked = now
            reportCamera(session, now)
            reportShots(session, now)
            findNewPeds(session, now)
        end
        showNewPeds(session, now)
        Wait(next(session.pending) and 0 or FOG_INTERVAL)
    end
end

RegisterNetEvent('rust_client:fog', function(enabled)
    if tonumber(source) ~= 65535 then return end
    if enabled ~= true then
        fog = nil
    elseif fog then
        fog.offset = nil
    else
        local session = {seen = {}, pending = {}, scanned = 0, sent = 0, shot = 0, checked = -FOG_INTERVAL}
        fog = session
        CreateThread(function() followFog(session) end)
    end
end)

local TYRES = {0, 1, 4, 5, 2, 3, 45, 47}
local NO_CRITICAL_HITS = 2

local function damagePed(ped, damage, kills)
    if kills then
        SetEntityHealth(ped, 0)
    else
        ApplyDamageToPed(ped, damage, true)
    end
end

local function damageVehicle(vehicle, damage, tyre, offset)
    damage = damage * GetVehicleHandlingFloat(vehicle, 'CHandlingData', 'fWeaponDamageMult')
    local driver = GetPedInVehicleSeat(vehicle, -1)
    if driver ~= 0 and IsPedAPlayer(driver) then damage = damage * 0.5 end
    SetVehicleBodyHealth(vehicle, math.max(GetVehicleBodyHealth(vehicle) - damage, 0.0))
    SetEntityHealth(vehicle, math.max(math.floor(GetEntityHealth(vehicle) - damage), 1))
    local engine = GetEntityBoneIndexByName(vehicle, 'engine')
    local impact = GetOffsetFromEntityInWorldCoords(vehicle, table.unpack(offset))
    if engine ~= -1 and #(GetWorldPositionOfEntityBone(vehicle, engine) - impact) < 0.8 then
        SetVehicleEngineHealth(vehicle, math.max(GetVehicleEngineHealth(vehicle) - damage, -4000.0))
    end
    if TYRES[tyre] and GetVehicleTyresCanBurst(vehicle) then
        SetVehicleTyreBurst(vehicle, TYRES[tyre], false, 100.0)
    end
end

RegisterNetEvent('rust_client:damage', function(damage, kills, hit)
    if tonumber(source) ~= 65535 then return end
    local entity = PlayerPedId()
    if hit then
        if not NetworkDoesEntityExistWithNetworkId(hit[1]) then return end
        entity = NetworkGetEntityFromNetworkId(hit[1])
        if not NetworkHasControlOfEntity(entity) then return end
    elseif GetPlayerInvincible(PlayerId()) then
        return
    end
    local _, bulletProof = GetEntityProofs(entity)
    if IsEntityDead(entity) or not GetEntityCanBeDamaged(entity) or bulletProof == 1 or bulletProof == true then return end
    if IsEntityAVehicle(entity) then
        damageVehicle(entity, damage, hit[2], hit[3])
    elseif IsEntityAPed(entity) then
        damagePed(entity, damage, kills and not (hit and GetPedConfigFlag(entity, NO_CRITICAL_HITS, true)))
    end
end)

CreateThread(function()
    TriggerServerEvent('rust_client:ready')
end)

AddEventHandler('onClientResourceStop', function(name)
    if name == GetCurrentResourceName() then
        for _, entry in pairs(blips) do remove(entry) end
    end
end)
