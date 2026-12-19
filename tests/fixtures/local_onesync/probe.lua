local model = GetHashKey('blista')
local spawn = vector3(195.17, -933.77, 30.69)
local carStart = vector3(188.0, -922.0, 30.7)
local carEnd = vector3(180.0, -913.0, 30.7)
local pistol = GetHashKey('WEAPON_PISTOL')
local pistolOrigin = vector3(-1337.0, -3044.0, 14.0)
local pistolTarget = vector3(-1337.0, -3029.0, 12.9)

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
                return ped, player
            end
        end
    end
end

RegisterCommand('rust_clothing_apply', function()
    local ped = PlayerPedId()
    for _, component in ipairs({ 11, 4, 6, 8, 3 }) do
        local current = GetPedDrawableVariation(ped, component)
        local count = GetNumberOfPedDrawableVariations(ped, component)
        for drawable = 0, count - 1 do
            if drawable ~= current and IsPedComponentVariationValid(ped, component, drawable, 0) then
                SetPedComponentVariation(ped, component, drawable, 0, 0)
                if GetPedDrawableVariation(ped, component) == drawable then
                    mark('clothing-local', ('%d %d %d %d %d'):format(GetPlayerServerId(PlayerId()),
                        GetEntityModel(ped), component, drawable, GetPedTextureVariation(ped, component)))
                    return
                end
            end
        end
    end
    mark('clothing-local', 'no alternate built-in variation')
end, false)

RegisterCommand('rust_clothing_observe', function(_, args)
    local serverId, modelHash = tonumber(args[1]), tonumber(args[2])
    local component, drawable, texture = tonumber(args[3]), tonumber(args[4]), tonumber(args[5])
    if not (serverId and modelHash and component and drawable and texture) then
        return
    end
    CreateThread(function()
        local result = waitFor(15000, function()
            local player = GetPlayerFromServerId(serverId)
            if player == -1 or player == PlayerId() then
                return
            end
            local ped = GetPlayerPed(player)
            if DoesEntityExist(ped) and IsEntityVisible(ped) and GetEntityModel(ped) == modelHash
                and GetPedDrawableVariation(ped, component) == drawable
                and GetPedTextureVariation(ped, component) == texture then
                return ('%d %d %d %d %d'):format(serverId, modelHash, component, drawable, texture)
            end
        end)
        mark('clothing-remote', result or 'variation timeout')
    end)
end, false)

local function pistolImpact(ped)
    local hit, coords = GetPedLastWeaponImpactCoord(ped)
    if hit then
        return ('%.4f %.4f %.4f'):format(coords.x, coords.y, coords.z), coords
    end
end

RegisterCommand('rust_pistol_range', function(_, args)
    CreateThread(function()
        local ped = PlayerPedId()
        local side = args[1] == 'observer' and 5.0 or 0.0
        SetEntityCoordsNoOffset(ped, pistolOrigin.x + side, pistolOrigin.y, pistolOrigin.z, false, false, true)
        SetEntityHeading(ped, 0.0)
        local loaded = waitFor(12000, function()
            RequestCollisionAtCoord(pistolTarget.x, pistolTarget.y, pistolTarget.z)
            return HasCollisionLoadedAroundEntity(ped)
        end)
        if args[1] == 'shooter' then
            GiveWeaponToPed(ped, pistol, 2, false, true)
            SetCurrentPedWeapon(ped, pistol, true)
            SetPedAmmo(ped, pistol, 2)
            SetAmmoInClip(ped, pistol, 1)
            TaskAimGunAtCoord(ped, pistolTarget.x, pistolTarget.y, pistolTarget.z, 5000, false, false)
        end
        mark('pistol-range', loaded and 'ready' or 'collision-timeout')
    end)
end, false)

RegisterCommand('rust_pistol_fire', function()
    CreateThread(function()
        local ped = PlayerPedId()
        local before = GetAmmoInPedWeapon(ped, pistol)
        TaskShootAtCoord(ped, pistolTarget.x, pistolTarget.y, pistolTarget.z, 850,
            GetHashKey('FIRING_PATTERN_SINGLE_SHOT'))
        local started = GetGameTimer()
        local impact
        repeat
            if before == 2 and GetAmmoInPedWeapon(ped, pistol) == 1 then
                impact = pistolImpact(ped)
            end
            Wait(0)
        until impact or GetGameTimer() - started >= 5000
        mark('pistol-local', impact or ('timeout ammo=%d selected=%s'):format(
            GetAmmoInPedWeapon(ped, pistol), GetSelectedPedWeapon(ped)))
    end)
end, false)

local expectedShooter

RegisterCommand('rust_pistol_observe', function()
    local _, player = remote()
    if player then
        expectedShooter = GetPlayerServerId(player)
    end
end, false)

AddEventHandler('rustPistol:rendered', function(shooter, x, y, z)
    if shooter == expectedShooter then
        mark('pistol-remote-rendered', ('%.4f %.4f %.4f'):format(x, y, z))
        expectedShooter = nil
    end
end)

local damageModes = { stationary = true, moving = true, covered = true }
local damageCover
local damageSample

local function clearDamageCover()
    if damageCover then
        DeleteEntity(damageCover)
        damageCover = nil
    end
end

local function hitDamageCover(coords)
    if not damageCover or not coords then
        return false
    end
    local point = GetOffsetFromEntityGivenWorldCoords(damageCover, coords.x, coords.y, coords.z)
    local minimum, maximum = GetModelDimensions(GetEntityModel(damageCover))
    local tolerance = 0.25
    return point.x >= minimum.x - tolerance and point.x <= maximum.x + tolerance
        and point.y >= minimum.y - tolerance and point.y <= maximum.y + tolerance
        and point.z >= minimum.z - tolerance and point.z <= maximum.z + tolerance, point, minimum, maximum
end

AddEventHandler('onClientResourceStop', function(resource)
    if resource == GetCurrentResourceName() then
        clearDamageCover()
    end
end)

RegisterCommand('rust_pistol_damage_setup', function(_, args)
    local mode, role = args[1], args[2]
    if not damageModes[mode] or (role ~= 'shooter' and role ~= 'target') then
        return
    end
    CreateThread(function()
        clearDamageCover()
        local ped = PlayerPedId()
        ClearPedTasksImmediately(ped)
        local y = pistolOrigin.y + (role == 'target' and 12.0 or 0.0)
        SetEntityCoordsNoOffset(ped, pistolOrigin.x, y, pistolOrigin.z, false, false, true)
        SetEntityHeading(ped, role == 'shooter' and 0.0 or 180.0)
        NetworkSetFriendlyFireOption(true)
        SetCanAttackFriendly(ped, true, false)
        if role == 'target' then
            SetEntityInvincible(ped, false)
            SetPedArmour(ped, 0)
            SetEntityHealth(ped, GetEntityMaxHealth(ped))
        else
            GiveWeaponToPed(ped, pistol, 2, false, true)
            SetCurrentPedWeapon(ped, pistol, true)
            SetPedAmmo(ped, pistol, 2)
            SetAmmoInClip(ped, pistol, 1)
        end
        local coverModel = GetHashKey('prop_container_01a')
        if mode == 'covered' then
            RequestModel(coverModel)
            RequestCollisionForModel(coverModel)
            local loaded = waitFor(5000, function()
                local collision = HasCollisionForModelLoaded(coverModel)
                return HasModelLoaded(coverModel) and (collision == true or collision == 1)
            end)
            if not loaded then
                mark('pistol-damage-ready-' .. mode, 'cover model timeout')
                return
            end
            local minimum, maximum = GetModelDimensions(coverModel)
            damageCover = CreateObjectNoOffset(coverModel, pistolOrigin.x, pistolOrigin.y + 6.0,
                pistolOrigin.z - 1.0 - minimum.z, false, false, false)
            SetModelAsNoLongerNeeded(coverModel)
            if not DoesEntityExist(damageCover) then
                damageCover = nil
                mark('pistol-damage-ready-' .. mode, 'cover creation failed')
                return
            end
            if maximum.y - minimum.y > maximum.x - minimum.x then
                SetEntityHeading(damageCover, 90.0)
            end
            SetEntityCollision(damageCover, true, true)
            FreezeEntityPosition(damageCover, true)
        end
        local ready = waitFor(12000, function()
            return HasCollisionLoadedAroundEntity(ped) and remote()
        end)
        mark('pistol-damage-ready-' .. mode, ready and 'ready' or 'actors or collision unavailable')
    end)
end, false)

AddEventHandler('entityDamaged', function(victim, culprit, weapon)
    local sample = damageSample
    if sample and victim == PlayerPedId() and weapon == pistol then
        sample.events = sample.events + 1
        if culprit == sample.shooter then
            sample.matching = sample.matching + 1
        end
        local hit, bone = GetPedLastDamageBone(victim)
        if hit then
            sample.bone = bone
        end
    end
end)

RegisterCommand('rust_pistol_damage_arm', function(_, args)
    local mode = args[1]
    if not damageModes[mode] or damageSample then
        return
    end
    CreateThread(function()
        local ped = PlayerPedId()
        local shooter = remote()
        if not shooter then
            mark('pistol-damage-armed-' .. mode, 'remote shooter unavailable')
            return
        end
        local health = GetEntityHealth(ped)
        local sample = { shooter = shooter, events = 0, matching = 0, bone = 0 }
        damageSample = sample
        ClearPedLastDamageBone(ped)
        if mode == 'moving' then
            TaskGoStraightToCoord(ped, pistolOrigin.x + 14.0, pistolOrigin.y + 12.0, pistolOrigin.z,
                1.0, 9000, 90.0, 0.0)
        end
        mark('pistol-damage-armed-' .. mode, 'ready')
        local previous, drops = health, 0
        local started = GetGameTimer()
        repeat
            local current = GetEntityHealth(ped)
            if current < previous then
                drops = drops + 1
            end
            previous = current
            Wait(0)
        until GetGameTimer() - started >= 7500
        damageSample = nil
        ClearPedTasks(ped)
        mark('pistol-damage-result-' .. mode, ('%d %d %d %d %d %d %d'):format(
            NetworkGetNetworkIdFromEntity(ped), health, GetEntityHealth(ped), drops,
            sample.events, sample.matching, sample.bone))
        clearDamageCover()
    end)
end, false)

local function damageAimError(point)
    local rotation = GetGameplayCamRot(2)
    local direction = point - GetGameplayCamCoord()
    local heading = GetHeadingFromVector_2d(direction.x, direction.y)
    local horizontal = math.sqrt(direction.x * direction.x + direction.y * direction.y)
    local pitch = math.deg(math.atan(direction.z, horizontal))
    return (heading - rotation.z + 180.0) % 360.0 - 180.0, pitch - rotation.x
end

local function prepareDamageAim(ped, target, mode)
    local direction = GetEntityCoords(target) - GetEntityCoords(ped)
    SetEntityHeading(ped, GetHeadingFromVector_2d(direction.x, direction.y))
    SetGameplayCamRelativeHeading(0.0)
    local chest = GetPedBoneCoords(target, 24818, 0.0, 0.0, 0.0)
    if mode == 'covered' then
        TaskAimGunAtCoord(ped, chest.x, chest.y, chest.z, 1900, false, false)
    else
        TaskAimGunAtEntity(ped, target, 1900, false)
    end
    local started = GetGameTimer()
    local yaw, pitch
    repeat
        Wait(0)
        chest = GetPedBoneCoords(target, 24818, 0.0, 0.0, 0.0)
        yaw, pitch = damageAimError(chest)
        if math.abs(yaw) <= 1.0 and math.abs(pitch) <= 1.0 and GetGameTimer() - started >= 300 then
            return chest, yaw, pitch
        end
        SetGameplayCamRelativeHeading(GetGameplayCamRelativeHeading() + yaw)
        SetGameplayCamRelativePitch(GetGameplayCamRelativePitch() + pitch, 1.0)
    until GetGameTimer() - started >= 1400
    return nil, yaw, pitch
end

RegisterCommand('rust_pistol_damage_shoot', function(_, args)
    local mode = args[1]
    if not damageModes[mode] then
        return
    end
    CreateThread(function()
        local ped = PlayerPedId()
        local position
        local distance, sight, speed
        local target = waitFor(4000, function()
            local candidate = remote()
            if not candidate then
                return
            end
            position = GetEntityCoords(candidate)
            distance = #(position - GetEntityCoords(ped))
            local los = HasEntityClearLosToEntity(ped, candidate, 17)
            sight = los == true or los == 1
            speed = GetEntitySpeed(candidate)
            if distance <= 22.0 and sight == (mode ~= 'covered') and (mode ~= 'moving' or speed > 0.3) then
                return candidate
            end
        end)
        local selected, ammo = GetSelectedPedWeapon(ped), GetAmmoInPedWeapon(ped, pistol)
        if not target or selected ~= pistol or ammo ~= 2 then
            mark('pistol-damage-shot-' .. mode, ('target=%s distance=%s los=%s speed=%s weapon=%s ammo=%d shooter=%s remote=%s')
                :format(tostring(target), tostring(distance), tostring(sight), tostring(speed), selected, ammo,
                    tostring(GetEntityCoords(ped)), tostring(position)))
            clearDamageCover()
            return
        end
        local id = NetworkGetNetworkIdFromEntity(target)
        local pattern = GetHashKey('FIRING_PATTERN_SINGLE_SHOT')
        local chest, yaw, pitch = prepareDamageAim(ped, target, mode)
        mark('pistol-damage-aim-' .. mode, ('camera yaw error %.3f pitch error %.3f'):format(yaw, pitch))
        if not chest then
            ClearPedTasks(ped)
            clearDamageCover()
            mark('pistol-damage-shot-' .. mode, 'camera could not settle on the target')
            return
        end
        if mode == 'covered' then
            TaskShootAtCoord(ped, chest.x, chest.y, chest.z, 850, pattern)
        else
            TaskShootAtEntity(ped, target, 850, pattern)
        end
        local started = GetGameTimer()
        local impact, coords
        repeat
            if GetAmmoInPedWeapon(ped, pistol) == 1 then
                impact, coords = pistolImpact(ped)
            end
            Wait(0)
        until impact or GetGameTimer() - started >= 1800
        ClearPedTasks(ped)
        local spent = 2 - GetAmmoInPedWeapon(ped, pistol)
        local coverConfirmed = true
        if mode == 'covered' then
            local confirmed, point, minimum, maximum = hitDamageCover(coords)
            coverConfirmed = confirmed
            mark('pistol-damage-cover-' .. mode, ('spent=%d impact=%s local=%s min=%s max=%s contained=%s'):format(
                spent, tostring(coords), tostring(point), tostring(minimum), tostring(maximum), tostring(confirmed)))
        end
        if not coverConfirmed then
            mark('pistol-damage-shot-' .. mode, 'cover impact unconfirmed')
        else
            mark('pistol-damage-shot-' .. mode, ('%d %d %s'):format(id, spent, impact or 'unavailable'))
        end
        clearDamageCover()
    end)
end, false)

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

local function vehicleWithPlate(plate)
    for _, car in ipairs(GetGamePool('CVehicle')) do
        if GetVehicleNumberPlateText(car):match('^' .. plate) then
            return car
        end
    end
end

local function createProbeVehicle(vehicleModel, coords, heading, plate)
    RequestModel(vehicleModel)
    if not waitFor(10000, function() return HasModelLoaded(vehicleModel) end) then
        return
    end
    local car = CreateVehicle(vehicleModel, coords.x, coords.y, coords.z, heading, true, true)
    SetModelAsNoLongerNeeded(vehicleModel)
    if DoesEntityExist(car) then
        SetVehicleNumberPlateText(car, plate)
        SetVehicleOnGroundProperly(car)
        return car
    end
end

RegisterCommand('rust_onesync_control_release', function()
    CreateThread(function()
        local ped = PlayerPedId()
        local car = GetVehiclePedIsIn(ped, false)
        if car ~= 0 and GetVehicleNumberPlateText(car):match('^RUST3889') then
            TaskLeaveVehicle(ped, car, 16)
            local left = waitFor(5000, function() return GetPedInVehicleSeat(car, -1) == 0 end)
            mark('control-release', left and NetworkGetNetworkIdFromEntity(car) or 'timeout')
        end
    end)
end, false)

local takeoverPosition = vector3(174.0, -907.0, 30.7)

RegisterCommand('rust_onesync_control_take', function()
    CreateThread(function()
        local car = waitFor(10000, function()
            local candidate = vehicleWithPlate('RUST3889')
            return candidate and GetPedInVehicleSeat(candidate, -1) == 0 and candidate
        end)
        if not car then
            mark('control-take', 'vehicle missing')
            return
        end
        local controlled = waitFor(15000, function()
            NetworkRequestControlOfEntity(car)
            return NetworkHasControlOfEntity(car) and NetworkGetEntityOwner(car) == PlayerId()
        end)
        if not controlled then
            mark('control-take', 'timeout')
            return
        end
        SetPedIntoVehicle(PlayerPedId(), car, -1)
        SetEntityCoordsNoOffset(car, takeoverPosition.x, takeoverPosition.y, takeoverPosition.z, false, false, false)
        mark('control-take', NetworkGetNetworkIdFromEntity(car))
    end)
end, false)

RegisterCommand('rust_onesync_control_observe', function()
    CreateThread(function()
        local id = waitFor(20000, function()
            local ped = remote()
            local car = ped and GetVehiclePedIsIn(ped, false) or 0
            if car ~= 0 and GetVehicleNumberPlateText(car):match('^RUST3889')
                and GetPedInVehicleSeat(car, -1) == ped
                and NetworkGetEntityOwner(car) ~= PlayerId()
                and #(GetEntityCoords(car) - takeoverPosition) < 4.0 then
                return NetworkGetNetworkIdFromEntity(car)
            end
        end)
        mark('control-observe', id or 'timeout')
    end)
end, false)

local tankPosition = vector3(-1337.0, -3044.0, 14.0)
local targetPosition = vector3(-1337.0, -3015.0, 14.0)

RegisterCommand('rust_onesync_weapon_target', function()
    CreateThread(function()
        local ped = PlayerPedId()
        local car = GetVehiclePedIsIn(ped, false)
        if car ~= 0 then
            TaskLeaveVehicle(ped, car, 16)
            waitFor(5000, function() return not IsPedInAnyVehicle(ped, false) end)
        end
        SetEntityCoordsNoOffset(ped, targetPosition.x + 12.0, targetPosition.y, targetPosition.z, false, false, true)
        waitFor(10000, function()
            RequestCollisionAtCoord(targetPosition.x, targetPosition.y, targetPosition.z)
            return HasCollisionLoadedAroundEntity(ped)
        end)
        local target = createProbeVehicle(model, targetPosition, 0.0, 'RUSTHIT')
        if not target then
            mark('weapon-target', 'failed')
            return
        end
        local previous = GetVehicleEngineHealth(target)
        mark('weapon-target', NetworkGetNetworkIdFromEntity(target))
        local hit = waitFor(25000, function()
            local health = GetVehicleEngineHealth(target)
            return health < previous - 1.0 and ('%.1f -> %.1f'):format(previous, health)
        end)
        mark('weapon-hit', hit or 'timeout')
    end)
end, false)

RegisterCommand('rust_onesync_weapon_fire', function()
    CreateThread(function()
        local ped = PlayerPedId()
        SetEntityCoordsNoOffset(ped, tankPosition.x + 6.0, tankPosition.y, tankPosition.z, false, false, true)
        waitFor(10000, function()
            RequestCollisionAtCoord(tankPosition.x, tankPosition.y, tankPosition.z)
            return HasCollisionLoadedAroundEntity(ped)
        end)
        local tank = createProbeVehicle(GetHashKey('rhino'), tankPosition, 0.0, 'RUSTGUN')
        local target = waitFor(15000, function() return vehicleWithPlate('RUSTHIT') end)
        if not (tank and target) then
            mark('weapon-fire', 'vehicle missing')
            return
        end
        SetPedIntoVehicle(ped, tank, -1)
        SetCurrentPedVehicleWeapon(ped, GetHashKey('VEHICLE_WEAPON_TANK'))
        local aiming = GetGameTimer()
        repeat
            Wait(0)
            local yaw, pitch = damageAimError(GetEntityCoords(target) + vector3(0.0, 0.0, 1.5))
            SetGameplayCamRelativeHeading(GetGameplayCamRelativeHeading() + yaw)
            SetGameplayCamRelativePitch(GetGameplayCamRelativePitch() + pitch, 1.0)
        until GetGameTimer() - aiming >= 1200
        if not DoesEntityExist(target) or GetPedInVehicleSeat(tank, -1) ~= ped then
            mark('weapon-fire', 'lost target or driver')
            return
        end
        local coords = GetEntityCoords(target)
        local started = GetGameTimer()
        repeat
            SetVehicleShootAtTarget(ped, 0, coords.x, coords.y, coords.z)
            SetControlNormal(0, 69, 1.0)
            Wait(0)
        until GetGameTimer() - started >= 180
        mark('weapon-fire', NetworkGetNetworkIdFromEntity(target))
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
