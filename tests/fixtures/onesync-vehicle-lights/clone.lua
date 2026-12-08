local raw = Citizen.InvokeNative
local integer = Citizen.ResultAsInteger()

local function record(label, named, hashed)
    print(('LIGHT-CLONE|%s|%s:%s|%s:%s'):format(label, type(named), tostring(named), type(hashed), tostring(hashed)))
end

RegisterNetEvent('vehicle_light:probe')
AddEventHandler('vehicle_light:probe', function(networkId)
    local car = NetworkGetEntityFromNetworkId(networkId)
    assert(car ~= 0 and DoesEntityExist(car))
    local red, green, blue = GetVehicleNeonColour(car)
    assert(red == 151 and green == 5 and blue == 37)
    record('headlights', GetVehicleHeadlightsColour(car), raw(0xD7147656, car, integer))
    for index = 0, 3 do
        record('neon_' .. index, GetVehicleNeonEnabled(car, index), raw(0x684BDBF2, car, index, integer))
    end
    for _, index in ipairs({-1, 0, 1, 2, 13, 14, 15, 31, 32}) do
        record('extra_' .. index, IsVehicleExtraTurnedOn(car, index), raw(0x042098B5, car, index, integer))
    end
    record('extra_omitted', IsVehicleExtraTurnedOn(car), raw(0x042098B5, car, integer))
    print('LIGHT-CLONE|done')
    TriggerClientEvent('vehicle_light:done', source)
end)

print('LIGHT-CLONE|ready')
