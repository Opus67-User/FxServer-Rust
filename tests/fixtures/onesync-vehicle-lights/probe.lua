local raw = Citizen.InvokeNative
local integer = Citizen.ResultAsInteger()

local function record(label, ...)
    local result = table.pack(...)
    local values = {}
    for i = 1, result.n do
        values[i] = type(result[i]) .. ':' .. tostring(result[i])
    end
    print(('LIGHT-PROBE|%s|%d|%s'):format(label, result.n, table.concat(values, '|')))
end

record('headlights_named', GetVehicleHeadlightsColour(0))
record('headlights_hash', raw(0xD7147656, 0, integer))
record('headlights_hash_default', raw(0xD7147656, 0))
record('neon_named', GetVehicleNeonEnabled(0, 3))
record('neon_hash', raw(0x684BDBF2, 0, 3, integer))
record('neon_hash_default', raw(0x684BDBF2, 0, 3))
record('extra_named', IsVehicleExtraTurnedOn(0, 2))
record('extra_hash', raw(0x042098B5, 0, 2, integer))
record('extra_hash_default', raw(0x042098B5, 0, 2))
print('LIGHT-PROBE|done')
