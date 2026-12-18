local enabled = false
local lastOffset, lastVehicle, lastSent

RegisterNetEvent('rust_fog:enabled', function(value)
    if tonumber(source) ~= 65535 then return end
    enabled = value == true
    lastOffset = nil
end)

CreateThread(function()
    local seen, pending, count, lastScan = {}, {}, -1, 0
    while true do
        if enabled then
            local now, active = GetGameTimer(), GetNumberOfPlayers()
            if count ~= active or now < lastScan or now - lastScan >= 100 then
                count, lastScan = active, now
                local me = PlayerId()
                for _, player in ipairs(GetActivePlayers()) do
                    if player ~= me then
                        local ped = GetPlayerPed(player)
                        if ped == 0 or not DoesEntityExist(ped) then
                            count = -1
                        elseif seen[player] ~= ped then
                            seen[player] = ped
                            pending[player] = now
                        end
                    end
                end
            end
            for player, start in pairs(pending) do
                local ped = seen[player]
                if now < start or now - start >= 500 or GetPlayerPed(player) ~= ped
                    or not DoesEntityExist(ped) then
                    pending[player] = nil
                else
                    local alpha = GetEntityAlpha(ped)
                    if alpha > 0 and alpha < 255 and IsEntityVisible(ped)
                        and not NetworkIsEntityFading(ped) and not NetworkIsPlayerFading(player) then
                        SetEntityAlpha(ped, 255, false)
                    end
                end
            end
        elseif next(seen) then
            seen, pending, count = {}, {}, -1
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
                if not lastOffset or vehicle ~= lastVehicle or #(offset - lastOffset) >= 0.02
                    or now < lastSent or now - lastSent >= 250 then
                    TriggerServerEvent('rust_fog:camera', vehicle, offset.x, offset.y, offset.z)
                    lastOffset, lastVehicle, lastSent = offset, vehicle, now
                end
            end
        end
        Wait(enabled and 50 or 200)
    end
end)
