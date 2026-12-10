local model = GetHashKey('a_m_m_business_01')
local vehicleModel = GetHashKey('blista')
local objectModel = GetHashKey('prop_barrel_02a')

local function enabled(value)
    return value == true or value == 1
end

local function waitUntil(check, timeout)
    local start = GetGameTimer()
    repeat
        if check() then return true end
        Wait(100)
    until GetGameTimer() - start >= timeout
    return false
end

local function entityFor(id)
    if not enabled(NetworkDoesEntityExistWithNetworkId(id)) then return 0 end
    return NetworkGetEntityFromNetworkId(id)
end

local function positionNear(entity, x, y, z, tolerance)
    local coords = GetEntityCoords(entity)
    return math.abs(coords.x - x) <= tolerance and math.abs(coords.y - y) <= tolerance
        and math.abs(coords.z - z) <= tolerance
end

CreateThread(function()
    if waitUntil(function()
        local coords = GetEntityCoords(PlayerPedId())
        return enabled(NetworkIsPlayerActive(PlayerId())) and enabled(IsScreenFadedIn())
            and math.abs(coords.x - 195) < 30 and math.abs(coords.y + 934) < 30
    end, 90000) then
        TriggerServerEvent('placement:ready')
    end
end)

RegisterNetEvent('placement:inspect', function(phase, firstId, secondId, offsetZ, exactZ)
    local first, second, third = false, false, false
    waitUntil(function()
        local a, b = entityFor(firstId), entityFor(secondId)
        if phase == 'streamed' then
            first = a ~= 0 and GetEntityType(a) == 1 and GetEntityModel(a) == model
            second = b ~= 0 and GetEntityType(b) == 2 and GetEntityModel(b) == vehicleModel
            third = first and positionNear(a, 199.0, -932.0, 30.7, 3.0)
        elseif phase == 'objects' then
            first = a ~= 0 and GetEntityType(a) == 3 and GetEntityModel(a) == objectModel
                and positionNear(a, 201.0, -929.0, offsetZ, 0.1)
            second = b ~= 0 and GetEntityType(b) == 3 and GetEntityModel(b) == objectModel
                and positionNear(b, 203.0, -929.0, exactZ, 0.1)
            third = first and second and GetEntityCoords(a).z - GetEntityCoords(b).z > 0.1
        elseif phase == 'seat' then
            first = a ~= 0 and GetEntityType(a) == 2 and GetEntityModel(a) == vehicleModel
            second = b ~= 0 and GetEntityType(b) == 1 and GetEntityModel(b) == model
            third = first and second and GetPedInVehicleSeat(a, -1) == b and GetVehiclePedIsIn(b, false) == a
        end
        return first and second and third
    end, 25000)
    TriggerServerEvent('placement:observation', phase, first, second, third)
end)

RegisterNetEvent('placement:place', function()
    RequestModel(objectModel)
    if not waitUntil(function() return enabled(HasModelLoaded(objectModel)) end, 10000) then
        print('ENTITY-PLACEMENT-CLIENT|failure|object-model')
        return
    end
    local offset = CreateObject(objectModel, 201.0, -929.0, 31.0, true, true, false)
    local exact = CreateObjectNoOffset(objectModel, 203.0, -929.0, 31.0, true, true, false)
    SetModelAsNoLongerNeeded(objectModel)
    if offset == 0 or exact == 0 then
        print('ENTITY-PLACEMENT-CLIENT|failure|object-handles')
        return
    end
    FreezeEntityPosition(offset, true)
    FreezeEntityPosition(exact, true)
    local offsetId, exactId
    if waitUntil(function()
        offsetId = NetworkGetNetworkIdFromEntity(offset)
        exactId = NetworkGetNetworkIdFromEntity(exact)
        return offsetId > 0 and exactId > 0
    end, 10000) then
        local offsetZ, exactZ = GetEntityCoords(offset).z, GetEntityCoords(exact).z
        print(('ENTITY-PLACEMENT-CLIENT|objects|%.4f|%.4f'):format(offsetZ, exactZ))
        TriggerServerEvent('placement:placed', offsetId, exactId, offsetZ, exactZ)
    end
end)
