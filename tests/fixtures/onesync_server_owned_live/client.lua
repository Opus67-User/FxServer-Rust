local function waitUntil(check, timeout)
    local start = GetGameTimer()
    repeat
        if check() then return true end
        Wait(100)
    until GetGameTimer() - start >= timeout
    return false
end

local function entityFor(id)
    if not NetworkDoesEntityExistWithNetworkId(id) then return 0 end
    return NetworkGetEntityFromNetworkId(id)
end

CreateThread(function()
    if waitUntil(function()
        local ped = PlayerPedId()
        local coords = GetEntityCoords(ped)
        return NetworkIsPlayerActive(PlayerId()) and IsScreenFadedIn()
            and math.abs(coords.x - 195) < 30 and math.abs(coords.y + 934) < 30
    end, 90000) then
        TriggerServerEvent('ownedProbe:ready')
    end
end)

RegisterNetEvent('ownedProbe:inspect', function(vehicleId, objectId)
    local vehicleModel, objectModel, vehicleBag, objectBag
    waitUntil(function()
        local vehicle, object = entityFor(vehicleId), entityFor(objectId)
        vehicleModel = vehicle ~= 0 and GetEntityModel(vehicle) == GetHashKey('blista')
        objectModel = object ~= 0 and GetEntityModel(object) == GetHashKey('prop_barrel_02a')
        vehicleBag = vehicle ~= 0 and Entity(vehicle).state.liveOwnershipProbe == 'vehicle'
        objectBag = object ~= 0 and Entity(object).state.liveOwnershipProbe == 'object'
        return vehicleModel and objectModel and vehicleBag and objectBag
    end, 25000)
    TriggerServerEvent('ownedProbe:observed', vehicleModel, objectModel, vehicleBag, objectBag)
end)

RegisterNetEvent('ownedProbe:deletion', function(vehicleId, objectId)
    local vehicleGone, objectGone
    waitUntil(function()
        vehicleGone, objectGone = entityFor(vehicleId) == 0, entityFor(objectId) == 0
        return vehicleGone and objectGone
    end, 25000)
    TriggerServerEvent('ownedProbe:removed', vehicleGone, objectGone)
end)
