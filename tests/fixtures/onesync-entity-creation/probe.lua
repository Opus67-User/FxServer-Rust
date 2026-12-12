local invoke = Citizen.InvokeNative
local model = 'a_m_m_business_01'
local hash = GetHashKey(model)
local function exists(entity)
    local result = DoesEntityExist(entity)
    assert(result == false or (result == 1 and math.type(result) == 'integer'))
    assert(invoke(0x3ac90869, entity) == result)
    assert(invoke(0x3ac90869, entity, Citizen.ResultAsInteger()) == (result or 0))
    return result == 1
end
local function row(name, ...)
    local args = {...}
    for i, value in ipairs(args) do args[i] = tostring(value) end
    print('ENTITY-CREATE|' .. name .. '|' .. table.concat(args, '|'))
end
local ped = CreatePed(9, model, 12.5, -14.75, 35.25, 45.0, false, false)
local p = GetEntityCoords(ped)
row('ped-named', ped > 0, exists(ped), GetEntityType(ped), GetEntityModel(ped) == hash,
    NetworkGetEntityOwner(ped), NetworkGetFirstEntityOwner(ped), GetEntityPopulationType(ped),
    GetEntityScript(ped), GetEntityHeading(ped), p.x, p.y, p.z, GetEntityHealth(ped), GetEntityMaxHealth(ped))
local raw = invoke(0x389ef71, 2, hash, 2.0, 3.0, 4.0, 8.0, true, true)
row('ped-hash', math.type(raw), raw > 0, exists(raw), GetEntityModel(raw) == hash)
row('object-no-client', CreateObject('prop_barrel_02a', 1.0, 2.0, 3.0, true, false, false),
    invoke(0x2f7aa05c, GetHashKey('prop_barrel_02a'), 1.0, 2.0, 3.0, true, false, false))
row('inside-invalid', CreatePedInsideVehicle(0, 4, model, -1, true, true), invoke(0x3000f092, 0, 4, hash, -1, true, true))
row('done')

local requested = {}
RegisterNetEvent('entity_create:request', function(vehicleId)
    local player = tonumber(source)
    local vehicle = NetworkGetEntityFromNetworkId(vehicleId)
    assert(vehicle ~= 0 and GetEntityType(vehicle) == 2)
    assert(CreatePedInsideVehicle(0, 4, model, -1, true, true) == 0)
    local object = CreateObject('prop_barrel_02a', vector3(1.25, -2.5, 3.75), true, false, true)
    local inside = invoke(0x3000f092, vehicle, 7, hash, -1, false, true)
    assert(math.type(object) == 'integer' and math.type(inside) == 'integer')
    assert(object > 0 and inside > 0 and object ~= inside)
    requested[player] = {object, inside}
    assert(not exists(object) and not exists(inside))
    row('pending', 'two-valid-unused-handles')
    TriggerClientEvent('entity_create:requested', player, {object, inside})
end)

RegisterNetEvent('entity_create:resolve', function(objectId, pedId)
    local player = tonumber(source)
    local handles = requested[player]
    assert(handles)
    local object, inside = handles[1], handles[2]
    assert(NetworkGetEntityFromNetworkId(objectId) == object)
    assert(NetworkGetEntityFromNetworkId(pedId) == inside)
    assert(NetworkGetNetworkIdFromEntity(object) == objectId)
    assert(NetworkGetNetworkIdFromEntity(inside) == pedId)
    assert(GetEntityType(object) == 3 and GetEntityType(inside) == 1)
    assert(exists(object) and exists(inside))
    assert(NetworkGetEntityOwner(object) == player and NetworkGetEntityOwner(inside) == player)
    row('resolved', 'matching-handles-and-owner')
    TriggerClientEvent('entity_create:resolved', player, true)
end)
