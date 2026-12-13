local ready = {}
local running = false

local function waitFor(test)
    local limit = GetGameTimer() + 12000
    repeat
        if test() then return true end
        Wait(50)
    until GetGameTimer() >= limit
    return false
end

local function probe(label, create, x, z)
    local entity = create(x, z)
    if not entity or entity == 0 or not waitFor(function() return DoesEntityExist(entity) end) then
        print('CHECK|' .. label .. '|missing')
        return
    end
    print(('CHECK|%s|%d|%d'):format(label, NetworkGetFirstEntityOwner(entity), NetworkGetEntityOwner(entity)))
    DeleteEntity(entity)
    assert(waitFor(function() return not DoesEntityExist(entity) end))
end

local function vehicle(x, z)
    return CreateVehicle(GetHashKey('blista'), x, -934.0, z, 0.0, true, true)
end

local function object(x, z)
    return CreateObject(GetHashKey('prop_roadcone02a'), x, -934.0, z, true, true, false)
end

RegisterNetEvent('focus:ready', function()
    ready[tonumber(source)] = true
    if running or not ready[1] or not ready[2] then return end
    running = true
    local positioned = waitFor(function()
        local a, b = GetEntityCoords(GetPlayerPed(1)), GetEntityCoords(GetPlayerPed(2))
        return math.abs(a.z - 50) < 1 and math.abs(b.z - 150) < 1
            and math.abs(a.x - 210) < 1 and math.abs(b.x - 230) < 1
    end)
    print('CHECK|positioned|' .. tostring(positioned))
    if positioned then
        probe('upper-car', vehicle, 210.0, 150.0)
        probe('lower-car', vehicle, 230.0, 50.0)
        probe('upper-object', object, 210.0, 150.0)
        probe('lower-object', object, 230.0, 50.0)
    end
    TriggerClientEvent('focus:finish', -1)
    print('CHECK|done')
end)
