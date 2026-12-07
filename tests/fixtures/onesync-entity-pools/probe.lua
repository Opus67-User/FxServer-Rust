local function flag(value)
    return value and 'true' or 'false'
end

local function same(a, b)
    if #a ~= #b then return false end
    for i, entity in ipairs(a) do
        if entity ~= b[i] then return false end
    end
    return true
end

local peds = GetAllPeds()
local vehicles = GetAllVehicles()
print(('ENTITY-POOL|registered|%d|%d|%s|%s|%d|%s'):format(
    #peds, #vehicles, flag(same(peds, GetGamePool('CPed'))),
    flag(same(vehicles, GetGamePool('CVehicle'))),
    GetNetTypeFromEntity(0), tostring(GetVehicleType(0))))
print(('ENTITY-POOL|empty|%d|%d|%d'):format(
    #GetGamePool('CObject'), #GetGamePool('CNetObject'), #GetGamePool('cped')))

if #peds > 0 then
    assert(#peds == 2 and #vehicles == 2)
    assert(GetPlayerPed('10') == peds[1] and GetPlayerPed('20') == peds[2])
    assert(GetNetTypeFromEntity(peds[1]) == 11 and GetNetTypeFromEntity(peds[2]) == 11)
    assert(GetVehicleType(peds[1]) == nil)
    assert(GetVehicleType(vehicles[1]) == 'automobile' and GetVehicleType(vehicles[2]) == 'bike')
    local as_object = Citizen.ResultAsObject2(function() end)
    assert(same(peds, Citizen.InvokeNative(0xB8584FEF, as_object)))
    assert(same(vehicles, Citizen.InvokeNative(0x332169F5, as_object)))
    assert(same(vehicles, Citizen.InvokeNative(0x2B9D4F50, 'CVehicle', as_object)))
    assert(Citizen.InvokeNative(0x23B2A641, vehicles[2], Citizen.ResultAsInteger()) == 1)
    assert(Citizen.InvokeNative(0xA273060E, vehicles[1], Citizen.ResultAsString()) == 'automobile')
    local vehicle_position = GetEntityCoords(vehicles[1])
    assert(vehicle_position.x == -108 and vehicle_position.y == 0 and vehicle_position.z == 94)
    assert(GetEntityCoords(peds[2]) == vehicle_position)
    assert(Citizen.InvokeNative(0x1647F1CB, peds[2], Citizen.ResultAsVector()) == vehicle_position)
    assert(Citizen.InvokeNative(0x1647F1CB, vehicles[1]) == 0x7fedcafe)
    local integer = Citizen.ResultAsInteger()
    assert(GetEntityModel(peds[2]) == 0x12345678 and GetEntityPopulationType(peds[2]) == 0)
    assert(GetEntityModel(vehicles[1]) == -19088744 and GetEntityPopulationType(vehicles[1]) == 7)
    assert(NetworkGetFirstEntityOwner(vehicles[1]) == 10)
    assert(Citizen.InvokeNative(0xDAFCB3EC, vehicles[1], integer) == GetEntityModel(vehicles[1]))
    assert(Citizen.InvokeNative(0xFC30DDFF, vehicles[1], integer) == 7)
    assert(Citizen.InvokeNative(0x1E546224, vehicles[1], integer) == 10)
    local linear = GetEntityVelocity(vehicles[1])
    assert(linear.x == 3 and linear.y == -4 and linear.z == 12)
    assert(Citizen.InvokeNative(0xC14C9B6B, vehicles[1], Citizen.ResultAsVector()) == linear)
    local angular = GetEntityRotationVelocity(vehicles[1])
    assert(angular.x == 0.5 and angular.y == -1 and angular.z == 2)
    assert(Citizen.InvokeNative(0x9BF8A73F, vehicles[1], Citizen.ResultAsVector()) == angular)
    assert(GetEntitySpeed(vehicles[1]) == 13)
    assert(Citizen.InvokeNative(0x9E1E4798, vehicles[1], Citizen.ResultAsFloat()) == 13)
    assert(GetEntitySpeed(peds[2]) == 0 and GetEntityVelocity(peds[2]).x == 0)
    local rotation = GetEntityRotation(vehicles[1])
    assert(math.abs(rotation.x - 15) < 0.1 and math.abs(rotation.y + 20) < 0.1)
    assert(math.abs(rotation.z + 35) < 0.1)
    assert(Citizen.InvokeNative(0x8FF45B04, vehicles[1], Citizen.ResultAsVector()) == rotation)
    assert(math.abs(GetEntityHeading(vehicles[1]) - 325) < 0.1)
    assert(Citizen.InvokeNative(0x972CC383, vehicles[1], Citizen.ResultAsFloat()) == GetEntityHeading(vehicles[1]))
    local ped_rotation = GetEntityRotation(peds[2])
    assert(ped_rotation.x == 0 and ped_rotation.y == 0)
    assert(math.abs(ped_rotation.z - 360 * 32 / 127) < 0.0001)
    assert(math.abs(GetPedDesiredHeading(peds[2]) - (360 - 360 * 64 / 127)) < 0.0001)
    assert(Citizen.InvokeNative(0xC182F76E, peds[2], Citizen.ResultAsFloat()) == GetPedDesiredHeading(peds[2]))
    local raw = Citizen.InvokeNative
    local float = Citizen.ResultAsFloat()
    local car = vehicles[1]
    assert(GetEntityHealth(car) == 901 and raw(0x8E3222B7, car, integer) == 901)
    assert(GetEntityMaxHealth(car) == 0)
    assert(GetVehicleEngineHealth(car) == -100 and raw(0x8880038A, car, float) == -100)
    assert(GetVehiclePetrolTankHealth(car) == 650 and raw(0xE41595CE, car, float) == 650)
    assert(GetVehicleBodyHealth(car) == 850 and raw(0x2B2FCC28, car, float) == 850)
    assert(IsVehicleTyreBurst(car, 0, false) == 1 and not IsVehicleTyreBurst(car, 0, true))
    assert(IsVehicleTyreBurst(car, 1, true) == 1 and not IsVehicleTyreBurst(car, 1, false))
    assert(not IsVehicleTyreBurst(car, -1, false) and not IsVehicleTyreBurst(car, 16, true))
    assert(raw(0x48C80210, car, 1, true, integer) == 1)
    assert(GetEntityHealth(peds[2]) == 420 and GetEntityMaxHealth(peds[2]) == 500)
    assert(GetPedMaxHealth(peds[2]) == 500 and raw(0xA45B6C8D, peds[2], integer) == 500)
    assert(raw(0xC7AE6AA1, peds[2], integer) == 500)
    assert(GetPedArmour(peds[2]) == 123 and raw(0x2CE311A7, peds[2], integer) == 123)
    assert(raw(0x63458C27, peds[2], integer) == GetPedCauseOfDeath(peds[2]))
    assert(GetPedSourceOfDamage(peds[2]) == car and raw(0x535DB43F, peds[2], integer) == car)
    assert(GetPedSourceOfDeath(peds[2]) == 0 and GetPedSourceOfDeath(peds[1]) == car)
    assert(raw(0x84ADF9EB, peds[1], integer) == car)
    assert(IsEntityVisible(car) == 1 and raw(0x120B4ED5, car, integer) == 1)
    assert(GetEntityCollisionDisabled(car) == 1 and raw(0xE8C0C629, car, integer) == 1)
    assert(IsEntityPositionFrozen(car) == 1 and raw(0xEDBE6ADD, car, integer) == 1)
    assert(GetIsVehicleEngineRunning(car) == 1 and raw(0x7DC6D022, car, integer) == 1)
    assert(IsVehicleEngineStarting(car) == false and raw(0xBB340D04, car, integer) == 0)
    assert(GetVehicleHandbrake(car) == 1 and raw(0x483B013C, car, integer) == 1)
    assert(GetVehicleRadioStationIndex(car) == 26 and raw(0x57037960, car, integer) == 26)
    assert(GetEntityScript(peds[2]) == nil)
    assert(GetEntityScript(car) == 'entity_pools' and raw(0xB7F70784, car, Citizen.ResultAsString()) == 'entity_pools')
    assert(GetEntityFromStateBagName('entity:' .. NetworkGetNetworkIdFromEntity(vehicles[1])) == vehicles[1])
    SetConvar('entity_pool_verified', '1')
end
