local invoke = Citizen.InvokeNative
local initial = Citizen.PointerValueIntInitialized

RegisterNetEvent('blip_probe:run', function(object)
    local player = tonumber(source)
    local entity = NetworkGetEntityFromNetworkId(object)
    assert(entity ~= 0)
    local coordinate = AddBlipForCoord(vector3(11.25, -12.5, 13.75))
    local radius = invoke(0x4626756c, -21.25, 22.5, 23.75, 24.0)
    local area = AddBlipForArea(31.25, -32.5, 33.75, 34.0, 35.0)
    local byEntity = AddBlipForEntity(entity)
    local bySource = invoke(0x30822554, player)
    local unknown = 424242
    assert(coordinate > 0x1000000 and radius > 0x1000000 and area > 0x1000000)
    assert(byEntity > 0x1000000 and bySource > 0x1000000)
    assert(AddBlipForEntity(0) == 0 and invoke(0x30822554, 0) == false)
    assert(GetBlipSprite(coordinate) == 0 and invoke(0x72ff2e73, radius) == false)
    assert(SetBlipSprite(radius, 12) == false and invoke(0x8dbbb0b9, radius, 43) == false)
    assert(SetBlipSprite(coordinate, -7) == false)
    assert(invoke(0x8dbbb0b9, unknown, 5) == false)
    assert(GetBlipSprite(radius) == 43 and invoke(0x72ff2e73, coordinate) == -7)
    assert(invoke(0x72ff2e73, unknown) == 5)
    assert(RemoveBlip(coordinate) == coordinate)
    assert(invoke(0xd8c3c1cd, initial(area)) == area)
    assert(GetBlipSprite(coordinate) == -7)
    local result = {coordinate, radius, area, byEntity, bySource}
    print('BLIP-LIVE|lua|creates=5|invalid=2|defaults=2|setter=4|cached=3|remove=2|retained=1')
    TriggerClientEvent('blip_probe:receipt', player, result)
end)
