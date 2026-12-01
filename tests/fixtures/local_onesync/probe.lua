local model = GetHashKey('blista')
local spawn = vector3(195.17, -933.77, 30.69)
local carStart = vector3(188.0, -922.0, 30.7)
local carEnd = vector3(180.0, -913.0, 30.7)

local function mark(name, value)
    print(('[OneSync probe] %s %s'):format(name, value))
end

local function waitFor(ms, check)
    local start = GetGameTimer()
    repeat
        local value = check()
        if value then
            return value
        end
        Wait(100)
    until GetGameTimer() - start >= ms
end

local function remote()
    for _, player in ipairs(GetActivePlayers()) do
        if player ~= PlayerId() then
            local ped = GetPlayerPed(player)
            if DoesEntityExist(ped) then
                return ped
            end
        end
    end
end

RegisterCommand('rust_onesync_population', function()
    CreateThread(function()
        local result = waitFor(25000, function()
            local own, other = 0, 0
            for _, ped in ipairs(GetGamePool('CPed')) do
                local kind = GetEntityPopulationType(ped)
                if not IsPedAPlayer(ped) and kind >= 1 and kind <= 5
                    and #(GetEntityCoords(ped) - spawn) < 150.0 and IsEntityVisible(ped)
                    and NetworkGetEntityIsNetworked(ped) and NetworkGetNetworkIdFromEntity(ped) > 0 then
                    if NetworkGetEntityOwner(ped) == PlayerId() then
                        own = own + 1
                    else
                        other = other + 1
                    end
                end
            end
            if own + other > 0 then
                return ('local=%d remote=%d'):format(own, other)
            end
        end)
        mark('population', result or 'timeout')
    end)
end, false)

RegisterCommand('rust_onesync_car_create', function()
    CreateThread(function()
        RequestModel(model)
        if not waitFor(10000, function() return HasModelLoaded(model) end) then
            mark('vehicle-create', 'model timeout')
            return
        end
        local car = CreateVehicle(model, carStart.x, carStart.y, carStart.z, 42.0, true, true)
        SetModelAsNoLongerNeeded(model)
        if not DoesEntityExist(car) then
            mark('vehicle-create', 'failed')
            return
        end
        SetVehicleNumberPlateText(car, 'RUST3889')
        SetVehicleOnGroundProperly(car)
        SetPedIntoVehicle(PlayerPedId(), car, -1)
        mark('vehicle-create', NetworkGetNetworkIdFromEntity(car))
    end)
end, false)

RegisterCommand('rust_onesync_car_move', function()
    local car = GetVehiclePedIsIn(PlayerPedId(), false)
    if car ~= 0 and GetVehicleNumberPlateText(car):match('^RUST3889') then
        SetEntityCoordsNoOffset(car, carEnd.x, carEnd.y, carEnd.z, false, false, false)
        mark('vehicle-move', NetworkGetNetworkIdFromEntity(car))
    end
end, false)

RegisterCommand('rust_onesync_car_observe', function(_, args)
    CreateThread(function()
        local goal = args[1] == 'end' and carEnd or carStart
        local id = waitFor(20000, function()
            local ped = remote()
            local car = ped and GetVehiclePedIsIn(ped, false) or 0
            if car ~= 0 and GetEntityModel(car) == model and IsEntityVisible(car)
                and GetVehicleNumberPlateText(car):match('^RUST3889')
                and #(GetEntityCoords(car) - goal) < 4.0 then
                return NetworkGetNetworkIdFromEntity(car)
            end
        end)
        mark('vehicle-observe-' .. (args[1] or 'start'), id or 'timeout')
    end)
end, false)

RegisterCommand('rust_onesync_ladder_observe', function()
    CreateThread(function()
        local result = waitFor(12000, function()
            local ped = remote()
            local z = ped and GetEntityCoords(ped).z
            return z and z > 30.1 and IsPedClimbing(ped) and ('z=%.2f'):format(z)
        end)
        mark('ladder-remote', result or 'timeout')
    end)
end, false)

RegisterCommand('rust_onesync_ladder_position', function(_, args)
    CreateThread(function()
        local x, y, z, heading = tonumber(args[1]), tonumber(args[2]), tonumber(args[3]), tonumber(args[4])
        if not (x and y and z and heading) then
            return
        end
        local ped = PlayerPedId()
        if IsPedInAnyVehicle(ped, false) then
            TaskLeaveVehicle(ped, GetVehiclePedIsIn(ped, false), 16)
            if not waitFor(5000, function() return not IsPedInAnyVehicle(ped, false) end) then
                mark('ladder-position', 'vehicle exit timeout')
                return
            end
        end
        RequestCollisionAtCoord(x, y, z)
        SetEntityCoordsNoOffset(ped, x, y, z, false, false, true)
        SetEntityHeading(ped, heading)
        waitFor(7500, function()
            RequestCollisionAtCoord(x, y, z)
            return HasCollisionLoadedAroundEntity(ped)
        end)
        mark('ladder-position', ('%.2f %.2f %.2f'):format(x, y, z))
    end)
end, false)

RegisterCommand('rust_onesync_ladder_climb', function()
    CreateThread(function()
        local ped = PlayerPedId()
        TaskClimbLadder(ped, true)
        local started = GetGameTimer()
        repeat
            if IsPedClimbing(ped) then
                SetControlNormal(0, 32, 1.0)
                local z = GetEntityCoords(ped).z
                if z > 30.1 then
                    mark('ladder-local', ('z=%.2f'):format(z))
                    return
                end
            end
            Wait(0)
        until GetGameTimer() - started >= 7500
        mark('ladder-local', 'timeout')
    end)
end, false)
