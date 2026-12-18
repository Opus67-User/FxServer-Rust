local enabled = false
local lastOffset, lastVehicle, lastSent

RegisterNetEvent('rust_fog:enabled', function(value)
    if tonumber(source) ~= 65535 then return end
    enabled = value == true
    lastOffset = nil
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
