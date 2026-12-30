local blips, tracked, polling = {}, {}, false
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

local function showNewPeds(session)
    local seen, pending, count, lastScan = {}, {}, -1, 0
    while fog == session do
        local now, active = GetGameTimer(), GetNumberOfPlayers()
        if count ~= active or now < lastScan or now - lastScan >= 100 then
            count, lastScan = active, now
            local me = PlayerId()
            local previous = seen
            seen = {}
            for _, player in ipairs(GetActivePlayers()) do
                if player ~= me then
                    local ped = GetPlayerPed(player)
                    seen[player] = ped
                    if previous[player] ~= ped then
                        pending[player] = now
                    end
                end
            end
        end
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
        Wait(0)
    end
end

local function reportCamera(session)
    local lastVehicle, lastSent
    while fog == session do
        local ped = PlayerPedId()
        local car = GetVehiclePedIsIn(ped, false)
        if car == 0 or NetworkGetEntityIsNetworked(car) then
            local vehicle = car == 0 and -1 or NetworkGetNetworkIdFromEntity(car)
            local offset = GetFinalRenderedCamCoord() - GetEntityCoords(car == 0 and ped or car)
            local now = GetGameTimer()
            local elapsed = lastSent and now - lastSent or 0
            local movement = session.offset and #(offset - session.offset) or 0
            if not session.offset or vehicle ~= lastVehicle or elapsed < 0 or elapsed >= 250
                or (elapsed >= 33 and movement >= 0.25)
                or (elapsed >= 50 and movement >= 0.02) then
                TriggerServerEvent('rust_client:camera', vehicle, offset.x, offset.y, offset.z)
                session.offset, lastVehicle, lastSent = offset, vehicle, now
            end
        end
        Wait(15)
    end
end

RegisterNetEvent('rust_client:fog', function(enabled)
    if tonumber(source) ~= 65535 then return end
    if enabled ~= true then
        fog = nil
    elseif fog then
        fog.offset = nil
    else
        local session = {}
        fog = session
        CreateThread(function() showNewPeds(session) end)
        CreateThread(function() reportCamera(session) end)
    end
end)

RegisterNetEvent('rust_client:damage', function(damage, kills)
    if tonumber(source) ~= 65535 then return end
    local ped = PlayerPedId()
    if IsEntityDead(ped) or GetPlayerInvincible(PlayerId()) or not GetEntityCanBeDamaged(ped) then return end
    if kills then
        SetEntityHealth(ped, 0)
    else
        ApplyDamageToPed(ped, damage, true)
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
