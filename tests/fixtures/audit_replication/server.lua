local observer, owner, vehicle, object, pending, result, parked
local trial = 1
local settings = {'distanceCulling', 'distanceCullVehicles', 'radiusFrequency', 'forceMigration'}

local function waitFor(test, timeout)
    local started = GetGameTimer()
    repeat
        if test() then return end
        Wait(100)
    until GetGameTimer() - started > timeout
    error('audit stage timeout')
end

local function record(stage, entity, value)
    local flags = {}
    for i, setting in ipairs(settings) do flags[i] = GetConvar('onesync_' .. setting, '?') end
    print(('AUDIT|%s|%d|%s|%d|%s'):format(stage, GetGameTimer(), table.concat(flags, ','),
        NetworkGetEntityOwner(entity), tostring(value)))
end

local function traceExit()
    local started = GetGameTimer()
    local crossed
    local function sample(stage)
        local ped = GetPlayerPed(tostring(owner))
        local driver = GetEntityCoords(ped)
        local car = GetEntityCoords(vehicle)
        local viewer = GetEntityCoords(GetPlayerPed(tostring(observer)))
        local now = GetGameTimer()
        if not crossed and driver.x > 850 then
            assert(stage ~= 'before', 'driver already distant')
            crossed = now
            stage = 'crossed'
        elseif crossed and now - crossed >= 3500 then
            stage = 'after'
        end
        print(('SCOPE|%s|%d|%d|%d|%d|%d|%d|%.2f,%.2f,%.2f|%.2f,%.2f,%.2f|%.2f,%.2f,%.2f|end'):format(
            stage, now, owner, observer, NetworkGetEntityOwner(vehicle), GetNumPlayerIndices(),
            GetVehiclePedIsIn(ped, false), car.x, car.y, car.z, driver.x, driver.y, driver.z,
            viewer.x, viewer.y, viewer.z))
        return stage == 'after'
    end
    Wait(250)
    sample('before')
    TriggerClientEvent('replication:exit', owner)
    repeat
        Wait(100)
        assert(crossed or GetGameTimer() - started <= 10000, 'driver exit timeout')
    until sample('tick')
end

RegisterNetEvent('replication:ready', function()
    local id = tonumber(source)
    if not observer then
        observer = id
        print('AUDIT|primary')
    elseif not owner and id ~= observer then
        owner = id
        TriggerClientEvent('replication:create', owner)
    end
end)

RegisterNetEvent('replication:report', function(stage, value)
    if tonumber(source) == observer and pending == stage then result = value end
end)

RegisterNetEvent('replication:parked', function(id)
    if tonumber(source) == owner then parked = id end
end)

local function observe(stage, id, entity, moving)
    Wait(2200)
    pending, result = stage, nil
    TriggerClientEvent('replication:observe', observer, stage, id, moving)
    waitFor(function() return result ~= nil end, 15000)
    record(stage, entity, result)
    pending = nil
end

RegisterNetEvent('replication:created', function(car, prop)
    if tonumber(source) ~= owner or vehicle then return end
    CreateThread(function()
        waitFor(function()
            vehicle = NetworkGetEntityFromNetworkId(car)
            object = NetworkGetEntityFromNetworkId(prop)
            return vehicle ~= 0 and object ~= 0 and NetworkGetEntityOwner(vehicle) == owner
                and NetworkGetEntityOwner(object) == owner
        end, 12000)
        local function move(x, occupied)
            TriggerClientEvent('replication:move', owner, x, occupied)
            waitFor(function()
                return math.abs(GetEntityCoords(object).x - x) < 3 and math.abs(GetEntityCoords(vehicle).x - x) < 3
                    and (GetVehiclePedIsIn(GetPlayerPed(tostring(owner)), false) == vehicle) == occupied
            end, 14000)
        end
        SetConvar('onesync_distanceCulling', 'true')
        SetConvar('onesync_distanceCullVehicles', 'false')
        SetConvar('onesync_radiusFrequency', 'true')
        SetConvar('onesync_forceMigration', 'false')
        move(520.0, true)
        observe('frequency-on', prop, object, true)
        SetConvar('onesync_radiusFrequency', 'false')
        observe('frequency-off', prop, object, true)
        local scopeOnly = GetConvar('audit_scope_only', '0') == '1'
        if scopeOnly then
            TriggerClientEvent('replication:traceVehicle', -1, car, owner)
            local delay = GetConvarInt('audit_scope_delay', 0)
            if delay > 0 then Wait(delay) end
        end
        move(900.0, true)
        observe('distant-occupied', car, vehicle, false)
        SetConvar('onesync_distanceCullVehicles', 'true')
        observe('vehicle-cull', car, vehicle, false)
        SetConvar('onesync_distanceCulling', 'false')
        observe('distance-off', car, vehicle, false)
        move(197.0, false)
        SetConvar('onesync_distanceCulling', 'true')
        SetConvar('onesync_radiusFrequency', 'true')
        observe('returned', prop, object, false)
        record('before-exit', vehicle, GetNumPlayerIndices())
        if scopeOnly then
            traceExit()
        else
            TriggerClientEvent('replication:exit', owner)
            waitFor(function() return GetEntityCoords(GetPlayerPed(tostring(owner))).x > 850 end, 10000)
            Wait(3500)
        end
        record('after-exit', vehicle, GetEntityCoords(GetPlayerPed(tostring(owner))).x)
        if scopeOnly then
            DeleteEntity(vehicle)
            DeleteEntity(object)
            if trial >= GetConvarInt('audit_scope_runs', 1) then
                print('AUDIT|done')
                return
            end
            print('TRIAL|done')
            Wait(3000)
            trial = trial + 1
            vehicle, object = nil, nil
            TriggerClientEvent('replication:resetTrial', owner)
            Wait(3000)
            print('AUDIT|primary')
            TriggerClientEvent('replication:create', owner)
            return
        end
        TriggerClientEvent('replication:park', owner)
        local stale
        waitFor(function()
            if not parked then return false end
            stale = NetworkGetEntityFromNetworkId(parked)
            return stale ~= 0 and NetworkGetEntityOwner(stale) == owner
        end, 15000)
        Wait(2000)
        record('pause', stale, GetEntityCoords(GetPlayerPed(tostring(owner))).x)
        Wait(11000)
        record('stale-disabled', stale, GetNumPlayerIndices())
        SetConvar('onesync_forceMigration', 'true')
        Wait(2000)
        record('stale-enabled', stale, GetNumPlayerIndices())
        DeleteEntity(stale)
        DeleteEntity(vehicle)
        DeleteEntity(object)
        print('AUDIT|done')
    end)
end)

RegisterNetEvent('replication:sample', function(id, t, state)
    print(('VTRACE|%s|%d|%d|%s'):format(source, id, t, state))
end)
