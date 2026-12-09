local driver, observer, parkedVehicle

RegisterNetEvent('populationProbe:ready', function()
    local player = tonumber(source)
    if not driver then
        driver = player
        print(('POPULATION|driver|%d'):format(player))
    elseif not observer and player ~= driver then
        observer = player
        SetPlayerRoutingBucket(observer, 31)
        print(('POPULATION|observer|%d'):format(player))
        TriggerClientEvent('populationProbe:enter', driver, true)
        TriggerClientEvent('populationProbe:enter', observer, false)
    end
end)

local prepared = {}
RegisterNetEvent('populationProbe:prepared', function()
    local player = tonumber(source)
    if player ~= driver and player ~= observer then return end
    prepared[player] = true
    if prepared[driver] and prepared[observer] then
        print('POPULATION|prepared')
    end
end)

RegisterCommand('population_probe_start', function(player)
    if player == 0 and driver and observer and prepared[driver] and prepared[observer] then
        TriggerClientEvent('populationProbe:create', driver)
    end
end, true)

RegisterNetEvent('populationProbe:created', function(ids)
    if tonumber(source) ~= driver then return end
    print(('POPULATION|created|%d'):format(#ids))
    local started = GetGameTimer()
    repeat
        local known = 0
        for _, id in ipairs(ids) do
            if NetworkGetEntityFromNetworkId(id) ~= 0 then known = known + 1 end
        end
        if known == #ids then
            print(('POPULATION|revealed|%d'):format(known))
            SetPlayerRoutingBucket(observer, 0)
            break
        end
        if GetGameTimer() - started >= 15000 then
            print(('POPULATION|known-timeout|%d'):format(known))
            return
        end
        Wait(100)
    until false
    TriggerClientEvent('populationProbe:observe', observer, ids)
end)

RegisterNetEvent('populationProbe:observed', function(count)
    if tonumber(source) ~= observer then return end
    print(('POPULATION|observed|%d'):format(count))
    TriggerClientEvent('populationProbe:drive', driver)
end)

RegisterNetEvent('populationProbe:vehicle', function(id)
    if tonumber(source) ~= driver then return end
    local vehicle = NetworkGetEntityFromNetworkId(id)
    local ped = GetPlayerPed(driver)
    if vehicle == 0 or ped == 0 or GetVehiclePedIsIn(ped, false) ~= vehicle then return end
    local position = GetEntityCoords(vehicle)
    print(('POPULATION|vehicle|%d|%.1f|%.1f'):format(id, position.x, position.y))
end)

RegisterNetEvent('populationProbe:parked', function(id)
    if tonumber(source) ~= driver then return end
    local vehicle = NetworkGetEntityFromNetworkId(id)
    if vehicle ~= 0 and GetVehiclePedIsIn(GetPlayerPed(driver), false) == vehicle then
        parkedVehicle = vehicle
        print('POPULATION|parked')
    end
end)

local function bucketRecord(stage)
    local occupied = GetVehiclePedIsIn(GetPlayerPed(driver), false) == parkedVehicle
    print(('POPULATION|%s|%d|%d|%s'):format(
        stage, GetPlayerRoutingBucket(driver), GetEntityRoutingBucket(parkedVehicle), occupied))
end

RegisterCommand('population_probe_toggle', function(player)
    if player ~= 0 or not parkedVehicle then return end
    CreateThread(function()
        bucketRecord('toggle-start')
        SetRoutingBucketPopulationEnabled(0, false)
        print('POPULATION|disabled-original')
        Wait(2000)
        SetEntityRoutingBucket(parkedVehicle, 31)
        SetPlayerRoutingBucket(driver, 31)
        bucketRecord('changed-bucket')
        Wait(2000)
        SetRoutingBucketPopulationEnabled(31, false)
        print('POPULATION|disabled-new')
        Wait(2000)
        SetRoutingBucketPopulationEnabled(0, true)
        SetRoutingBucketPopulationEnabled(31, true)
        SetEntityRoutingBucket(parkedVehicle, 0)
        SetPlayerRoutingBucket(driver, 0)
        bucketRecord('returned-bucket')
        Wait(2000)
        bucketRecord('toggle-done')
    end)
end, true)
