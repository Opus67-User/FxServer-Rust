local invoke = Citizen.InvokeNative
local int, str = Citizen.ResultAsInteger(), Citizen.ResultAsString()
local float, long = Citizen.ResultAsFloat(), Citizen.ResultAsLong()
local vector, object = Citizen.ResultAsVector(), Citizen.ResultAsObject2()
local always = Citizen.ReturnResultAnyway()
local pointer = Citizen.PointerValueIntInitialized
local rows = {}

local function record(name, ...)
    local values = table.pack(pcall(...))
    for index = 1, values.n do
        local value = values[index]
        local kind = math.type(value) or type(value)
        values[index] = kind == 'string' and ('%q'):format(value) or kind .. '=' .. tostring(value)
        values[index] = values[index]:gsub('[^ -~]', function(byte) return ('\\x%02x'):format(byte:byte()) end)
    end
    rows[#rows + 1] = 'UNLISTED|' .. name .. '|' .. table.concat(values, '|')
    print(rows[#rows])
end

local get, property = 0x867e9676, 0xb4ce2238
SetResourceKvp('text', 'hello')
SetResourceKvpInt('int', 77)
SetResourceKvpInt('negative', -5)
SetResourceKvpFloat('float', 1.25)
SetResourceKvpFloat('whole', 3.0)
record('kvp.missing', invoke, get, 'missing')
record('kvp.missing.string', invoke, get, 'missing', str)
record('kvp.text', invoke, get, 'text', str)
record('kvp.int', invoke, get, 'int')
record('kvp.int.integer', invoke, get, 'int', int)
record('kvp.negative', invoke, get, 'negative')
record('kvp.negative.long', invoke, get, 'negative', long)
record('kvp.float', invoke, get, 'float')
record('kvp.float.float', invoke, get, 'float', float)
record('kvp.whole', invoke, get, 'whole')
record('kvp.whole.float', invoke, get, 'whole', float)
record('kvp.object', invoke, get, 'int', object)
record('kvp.vector', invoke, get, 'int', vector)
record('kvp.nil', invoke, get)
record('property.keys', invoke, property, 'rocksdb.estimate-num-keys', str)
record('property.unknown', invoke, property, 'unknown', str)
record('property.nil', invoke, property, str)

local raw = 0xff364207
record('raw.missing', invoke, raw, 'missing', pointer(9), str)
record('raw.text', invoke, raw, 'text', pointer(9), str)
record('raw.text.always', invoke, raw, 'text', pointer(9), always, str)
record('raw.int', invoke, raw, 'int', pointer(0), str)
record('raw.nil', invoke, raw, nil, pointer(9), str)

local car = invoke(0x0722a2ca, GetHashKey('blista'), 10.0, 20.0, 30.0, 90.0, int)
record('car', function()
    return GetEntityType(car), GetVehicleType(car), GetEntityCoords(car), GetEntityHeading(car),
        GetEntityRotation(car), GetEntityPopulationType(car), GetEntityScript(car), NetworkGetEntityOwner(car)
end)
record('car.heading', function()
    return GetEntityHeading(invoke(0x0722a2ca, GetHashKey('blista'), 10.0, 20.0, 30.0, int))
end)
local cone = CreateObjectNoOffset(GetHashKey('prop_roadcone02a'), 1.0, 2.0, 3.0, true, true, false)
record('cone', function()
    return GetEntityRotation(cone), GetEntityHeading(cone), GetEntityVelocity(cone), GetEntityRotationVelocity(cone),
        GetEntitySpeed(cone), GetEntityAttachedTo(cone), GetEntityPopulationType(cone), GetEntityScript(cone)
end)

local release = 0xadf2267c
record('release.zero', invoke, release, pointer(0))
record('release.zero.always', invoke, release, pointer(0), always)
record('release.invalid', invoke, release, pointer(12345678))
for name, entity in pairs({car = car}) do
    record('release.' .. name, invoke, release, pointer(entity))
    record('release.' .. name .. '.after', function()
        return DoesEntityExist(entity), GetEntityScript(entity), HasEntityBeenMarkedAsNoLongerNeeded(entity)
    end)
end
record('release.cone', invoke, release, pointer(cone), always)
record('release.cone.after', function() return DoesEntityExist(cone), GetEntityScript(cone) end)

local lockdown = 0x0071321b
local function mode() return GetConvar('sv_entityLockdown', 'missing') end
record('lockdown.before', mode)
record('lockdown.strict', invoke, lockdown, 'strict')
record('lockdown.after', mode)
record('lockdown.unknown', invoke, lockdown, 'unknown')
record('lockdown.unknown.after', mode)
record('lockdown.nil', invoke, lockdown)
record('lockdown.reset', invoke, lockdown, 'inactive', int)
record('lockdown.reset.after', mode)
SetConvar('unlisted_rows', table.concat(rows, '\n'))
