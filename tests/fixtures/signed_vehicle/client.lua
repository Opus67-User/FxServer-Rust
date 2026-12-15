CreateThread(function()
    while not NetworkIsSessionStarted() do Wait(100) end
    exports.spawnmanager:spawnPlayer({x=225.0,y=-810.0,z=30.5,heading=0.0,model='a_m_y_skater_01'},function()
        Wait(2000)
        TriggerServerEvent('live:ready')
    end)
end)

RegisterNetEvent('live:vehicle', function(netId)
    local deadline = GetGameTimer() + 15000
    while GetGameTimer() < deadline do
        if NetworkDoesEntityExistWithNetworkId(netId) then
            local car = NetToVeh(netId)
            if car ~= 0 and NetworkHasControlOfEntity(car) then
                SetVehicleColours(car, 27, 42)
                SetVehicleNumberPlateText(car, 'FXTEST')
                SetVehicleDoorsLocked(car, 2)
                SetVehicleEngineOn(car, true, true, false)
                SetVehicleLights(car, 3)
                SetVehicleFullbeam(car, true)
                Wait(1000)
                local a, b = GetVehicleColours(car)
                TriggerServerEvent('live:changed', a == 27 and b == 42 and GetVehicleDoorLockStatus(car) == 2)
                return
            end
        end
        Wait(100)
    end
    TriggerServerEvent('live:timeout')
end)
