local raw = Citizen.InvokeNative
local integer = Citizen.ResultAsInteger()
local extra = 0x042098B5

local function record(label, value)
    print(('LIGHT-SPAWN|%s|%s:%s'):format(label, type(value), tostring(value)))
end

CreateThread(function()
    local car = CreateVehicleServerSetter(GetHashKey('adder'), 'automobile', 0, 0, 30, 0)
    assert(car ~= 0 and DoesEntityExist(car))
    record('headlights_named', GetVehicleHeadlightsColour(car))
    record('headlights_hash', raw(0xD7147656, car, integer))
    record('neon_named', GetVehicleNeonEnabled(car, 0))
    record('neon_hash', raw(0x684BDBF2, car, 0, integer))
    record('extra_named', IsVehicleExtraTurnedOn(car, 0))
    record('extra_hash', raw(extra, car, 0, integer))
    record('extra_hash_default', raw(extra, car, 0))
    record('extra_named_omitted', IsVehicleExtraTurnedOn(car))
    record('extra_hash_omitted', raw(extra, car, integer))
    record('extra_hash_nil', raw(extra, car, nil, integer))
    record('extra_hash_negative', raw(extra, car, -1, integer))
    record('extra_hash_high', raw(extra, car, 15, integer))
    print('LIGHT-SPAWN|done')
end)
