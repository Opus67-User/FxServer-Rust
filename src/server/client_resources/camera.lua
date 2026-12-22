local enabled = false
local lastOffset, lastVehicle, lastSent
local seen, pending, count = {}, {}, -1

RegisterNetEvent('rust_fog:enabled', function(value)
    if tonumber(source) ~= 65535 then return end
    enabled = value == true
    lastOffset = nil
    if not enabled then
        seen, pending, count = {}, {}, -1
    end
end)

CreateThread(function()
    local lastScan = 0
    while true do
        if enabled then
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
        end
        Wait(enabled and 0 or 200)
    end
end)

CreateThread(function()
    TriggerServerEvent('rust_fog:ready')
    while true do
        if enabled then
            local ped = PlayerPedId()
            local car = GetVehiclePedIsIn(ped, false)
            if car == 0 or NetworkGetEntityIsNetworked(car) then
                local vehicle = car == 0 and -1 or NetworkGetNetworkIdFromEntity(car)
                local offset = GetFinalRenderedCamCoord() - GetEntityCoords(car == 0 and ped or car)
                local now = GetGameTimer()
                local elapsed = lastSent and now - lastSent or 0
                local movement = lastOffset and #(offset - lastOffset) or 0
                if not lastOffset or vehicle ~= lastVehicle or elapsed < 0 or elapsed >= 250
                    or (elapsed >= 33 and movement >= 0.25)
                    or (elapsed >= 50 and movement >= 0.02) then
                    TriggerServerEvent('rust_fog:camera', vehicle, offset.x, offset.y, offset.z)
                    lastOffset, lastVehicle, lastSent = offset, vehicle, now
                end
            end
        end
        Wait(enabled and 15 or 200)
    end
end)
