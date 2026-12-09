local vehicleModel = GetHashKey('blista')
local objectModel = GetHashKey('prop_box_wood02a_pu')
local objectCount = 40
local start = vector3(-1250.0, -3147.0, 14.0)
local car

local function waitUntil(check, milliseconds)
    local started = GetGameTimer()
    repeat
        if check() then return true end
        Wait(100)
    until GetGameTimer() - started >= milliseconds
    return false
end

local function loadModel(model)
    RequestModel(model)
    return waitUntil(function() return HasModelLoaded(model) end, 10000)
end

CreateThread(function()
    if waitUntil(function()
        local position = GetEntityCoords(PlayerPedId())
        return NetworkIsPlayerActive(PlayerId()) and IsScreenFadedIn()
            and math.abs(position.x - 195) < 30 and math.abs(position.y + 934) < 30
    end, 90000) then
        TriggerServerEvent('populationProbe:ready')
    end
end)

RegisterNetEvent('populationProbe:enter', function(driving)
    local ped = PlayerPedId()
    local x = start.x + (driving and 0 or 20)
    SetEntityCoordsNoOffset(ped, x, start.y, start.z + 1.0, false, false, false)
    if waitUntil(function()
        RequestCollisionAtCoord(x, start.y, start.z)
        return HasCollisionLoadedAroundEntity(ped)
    end, 15000) and loadModel(vehicleModel) and loadModel(objectModel) then
        TriggerServerEvent('populationProbe:prepared')
    end
end)

RegisterNetEvent('populationProbe:create', function()
    local objects, ids = {}, {}
    for index = 1, objectCount do
        local x = start.x + 7.0 + index % 8 * 2.0
        local y = start.y - 20.0 - index // 8 * 2.0
        objects[index] = CreateObjectNoOffset(objectModel, x, y, start.z, true, true, false)
        FreezeEntityPosition(objects[index], true)
    end
    local count = 0
    if waitUntil(function()
        count = 0
        for index, object in ipairs(objects) do
            if not NetworkGetEntityIsNetworked(object) then NetworkRegisterEntityAsNetworked(object) end
            ids[index] = NetworkGetEntityIsNetworked(object) and NetworkGetNetworkIdFromEntity(object) or 0
            if ids[index] ~= 0 then count = count + 1 end
        end
        return count == objectCount
    end, 15000) then
        TriggerServerEvent('populationProbe:created', ids)
    else
        print(('POPULATION|networked-timeout|%d|%d'):format(count, objectCount))
    end
end)

RegisterNetEvent('populationProbe:observe', function(ids)
    local count
    waitUntil(function()
        count = 0
        for _, id in ipairs(ids) do
            if NetworkDoesEntityExistWithNetworkId(id)
                and GetEntityModel(NetworkGetEntityFromNetworkId(id)) == objectModel then
                count = count + 1
            end
        end
        return count == #ids
    end, 30000)
    TriggerServerEvent('populationProbe:observed', count)
end)

RegisterNetEvent('populationProbe:drive', function()
    local ped = PlayerPedId()
    car = CreateVehicle(vehicleModel, start.x, start.y, start.z, 60.0, true, true)
    SetVehicleOnGroundProperly(car)
    SetPedIntoVehicle(ped, car, -1)
    if not waitUntil(function()
        return NetworkGetEntityIsNetworked(car) and GetPedInVehicleSeat(car, -1) == ped
    end, 10000) then return end
    local id = NetworkGetNetworkIdFromEntity(car)
    local started = GetGameTimer()
    local reported = started - 1000
    repeat
        SetVehicleForwardSpeed(car, 30.0)
        if GetGameTimer() - reported >= 1000 then
            TriggerServerEvent('populationProbe:vehicle', id)
            reported = GetGameTimer()
        end
        Wait(100)
    until GetGameTimer() - started >= 24000 or GetPedInVehicleSeat(car, -1) ~= ped
    SetVehicleForwardSpeed(car, 0.0)
    TriggerServerEvent('populationProbe:vehicle', id)
    if GetPedInVehicleSeat(car, -1) == ped then
        TriggerServerEvent('populationProbe:parked', id)
    end
end)
