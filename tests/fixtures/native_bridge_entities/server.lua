local invoke = Citizen.InvokeNative
entity_records = {}
local integer = Citizen.ResultAsInteger()
local function record(name, ...)
    local result = table.pack(...)
    local text = 'ENTITY-HASH|' .. name .. '|' .. result.n
    for i = 1, result.n do
        local value = result[i]
        text = text .. '|' .. (math.type(value) or type(value)) .. '=' .. tostring(value)
    end
    entity_records[#entity_records + 1] = text
    print(text)
end

local car = invoke(0x6ae51d4b, GetHashKey('blista'), 'automobile', vector3(25.25, -50.5, 64.0), 60.0, integer)
local object = invoke(0x58040420, GetHashKey('prop_roadcone02a'), 20.25, 30.875, 15.0, false, false, true, integer)
record('car', car > 0, GetVehicleType(car), GetEntityModel(car) == GetHashKey('blista'))
record('object', object > 0, GetEntityType(object), GetEntityModel(object) == GetHashKey('prop_roadcone02a'))
record('default', invoke(0xd16ea02f, car))
record('default-int', invoke(0xd16ea02f, car, integer))
record('set-orphan', invoke(0x489e9162, car, 2))
record('orphan', invoke(0xd16ea02f, car, integer))
record('named-orphan', GetEntityOrphanMode(car))
record('entity-radius', invoke(0xd3a183a3, car, 120.0))
record('missing-player', invoke(0x8a2fbad4, '9999', 90.0))
record('delete', invoke(0xfaa3d236, object))
record('delete-car', invoke(0xfaa3d236, car, integer))

function verify_hash_entities()
    return car, object
end
