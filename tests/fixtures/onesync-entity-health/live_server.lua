local ped_record, car_record, done
local reports = 0
local raw = Citizen.InvokeNative
local integer, float = Citizen.ResultAsInteger(), Citizen.ResultAsFloat()

RegisterNetEvent('health_probe:report', function(id)
    if done then return end
    reports = reports + 1
    local player = tonumber(source)
    local ped = GetPlayerPed(tostring(player))
    if not ped_record and ped ~= 0 then
        local current, maximum, armour = GetEntityHealth(ped), GetPedMaxHealth(ped), GetPedArmour(ped)
        if reports % 10 == 1 then
            print(('HEALTH-DETAIL|ped|%d|%d|%d'):format(current, maximum, armour))
        end
        if current == 180 and maximum == 200 and armour == 40 then
            assert(raw(0x8E3222B7, ped, integer) == current)
            assert(raw(0xA45B6C8D, ped, integer) == maximum)
            assert(raw(0x2CE311A7, ped, integer) == armour)
            assert(GetEntityMaxHealth(ped) == maximum and raw(0xC7AE6AA1, ped, integer) == maximum)
            ped_record = ('HEALTH-LIVE|ped|%d|%d|%d'):format(current, maximum, armour)
        end
    end
    local car = NetworkGetEntityFromNetworkId(id)
    if reports % 10 == 1 and car == 0 then print('HEALTH-DETAIL|missing-vehicle|' .. tostring(id)) end
    if not car_record and car ~= 0 and NetworkGetEntityOwner(car) == player then
        local engine = GetVehicleEngineHealth(car)
        local petrol = GetVehiclePetrolTankHealth(car)
        local body = GetVehicleBodyHealth(car)
        local tyre = IsVehicleTyreBurst(car, 0, false)
        if reports % 10 == 1 then
            print(('HEALTH-DETAIL|vehicle|%g|%g|%g|%s|%s'):format(engine, petrol, body, tostring(tyre),
                tostring(IsVehicleTyreBurst(car, 0, true))))
        end
        if engine == 650 and petrol == 700 and body == 850 and tyre then
            assert(raw(0x8880038A, car, float) == engine)
            assert(raw(0xE41595CE, car, float) == petrol)
            assert(raw(0x2B2FCC28, car, float) == body)
            assert(raw(0x48C80210, car, 0, false, integer) == 1)
            car_record = ('HEALTH-LIVE|vehicle|%d|%d|%d|%s'):format(engine, petrol, body, tostring(tyre))
        end
    end
    if ped_record and car_record then
        done = true
        print(ped_record)
        print(car_record)
        print('HEALTH-LIVE|done')
        TriggerClientEvent('health_probe:confirm', player)
    end
end)
