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
    assert(GetEntityFromStateBagName('entity:' .. NetworkGetNetworkIdFromEntity(vehicles[1])) == vehicles[1])
    SetConvar('entity_pool_verified', '1')
end
