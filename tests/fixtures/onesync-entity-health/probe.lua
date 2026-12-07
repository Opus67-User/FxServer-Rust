local integer = Citizen.ResultAsInteger()
local float = Citizen.ResultAsFloat()
local raw = Citizen.InvokeNative
for _, probe in ipairs({
    {'entity', GetEntityHealth, 0x8E3222B7, integer},
    {'entity-maximum', GetEntityMaxHealth, 0xC7AE6AA1, integer},
    {'ped-maximum', GetPedMaxHealth, 0xA45B6C8D, integer},
    {'armour', GetPedArmour, 0x2CE311A7, integer},
    {'cause', GetPedCauseOfDeath, 0x63458C27, integer},
    {'damage-source', GetPedSourceOfDamage, 0x535DB43F, integer},
    {'death-source', GetPedSourceOfDeath, 0x84ADF9EB, integer},
    {'engine', GetVehicleEngineHealth, 0x8880038A, float},
    {'tank', GetVehiclePetrolTankHealth, 0xE41595CE, float},
    {'body', GetVehicleBodyHealth, 0x2B2FCC28, float},
}) do
    print(('HEALTH-PROBE|%s|%g|%g'):format(probe[1], probe[2](0), raw(probe[3], 0, probe[4])))
end
print(('HEALTH-PROBE|tyre|%s|%g'):format(
    tostring(IsVehicleTyreBurst(0, 0, false)), raw(0x48C80210, 0, 0, false, integer)))
print('HEALTH-PROBE|done')
