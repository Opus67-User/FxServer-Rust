coordinate_records = {}
local function record(id, ...)
    local values = table.pack(...)
    local fields = {'COORD', id, tostring(values.n)}
    for i = 1, values.n do
        local value = values[i]
        fields[#fields + 1] = (math.type(value) or type(value)) .. '=' .. tostring(value)
    end
    local line = table.concat(fields, '|')
    coordinate_records[#coordinate_records + 1] = line
    print(line)
end

local center = vector3(-1.5, 2.0, -3.0)
local point = vector4(-1.5, 2.0, -3.0, 5.0)
local xy = vector2(-1.5, 2.0)
local sphere = CreateColshapeSphere(center, 5.0)
record('sphere', GetColshapeSphereData(sphere))
record('sphere-xy', GetColshapeSphereData(CreateColshapeSphere(xy, -3.0, 5.0)))
record('sphere-xyzw', GetColshapeSphereData(CreateColshapeSphere(point)))
record('sphere-quat', GetColshapeSphereData(CreateColshapeSphere(quat(5, -1.5, 2, -3))))
record('sphere-no-radius', GetColshapeSphereData(CreateColshapeSphere(center)))
record('circle', GetColshapeCircleData(CreateColshapeCircle(xy, 5.0)))
record('cuboid', GetColshapeCuboidData(CreateColshapeCuboid(center, vector3(4, 6, 8))))
record('cylinder', GetColshapeCylinderData(CreateColshapeCylinder(center, vector2(4, 6))))
record('rectangle', GetColshapeRectangleData(CreateColshapeRectangle(center, vector2(4, 6), 0.25)))
record('inside', IsPointInsideColshape(sphere, center))
record('edge', IsPointInsideColshape(sphere, xy, 2.0))
record('outside', IsPointInsideColshape(sphere, vector3(-1.5, 2, 2.125)))
record('inside-xyzw', IsPointInsideColshape(sphere, point))
record('polygon', IsPointInsideColshape(CreateColshapePolygon(-4.0, 0.0, {-4, 0, 2, 0, -4, 6}), center))

local calls = 0
local wrapped = setmetatable({pos = center}, {__data = function(self)
    calls = calls + 1
    return self.pos
end})
local invoke = Citizen.InvokeNative
local integer = Citizen.ResultAsInteger()
local explicit = Citizen.ReturnResultAnyway()
record('field', GetColshapeSphereData(CreateColshapeSphere({__data = center}, 5.0)))
record('method', IsPointInsideColshape(sphere, wrapped), calls)
record('hash-field', invoke(0x324dcfa6, sphere, {__data = point}, explicit))
record('hash-method', GetColshapeSphereData(invoke(0xb6710acb, wrapped, 5.0, integer)))
record('extra-slots', IsPointInsideColshape(sphere, center, wrapped, wrapped, wrapped), calls)
record('bad-field', pcall(IsPointInsideColshape, sphere, {__data = {}}))
record('bad-method', pcall(IsPointInsideColshape, sphere, setmetatable({}, {__data = function() return {} end})))
record('bad-extra', pcall(CreateColshapeSphere, center, 5.0, {}))

local f, i, v = Citizen.PointerValueFloat(), Citizen.PointerValueInt(), Citizen.PointerValueVector()
local get = 0xff94c6db
record('floats', invoke(get, sphere, f, f, f, f))
record('ints', invoke(get, sphere, i, i, i, i, explicit))
record('mixed', invoke(get, sphere, v, i, f, v, integer))
record('initialized', invoke(get, sphere, Citizen.PointerValueIntInitialized(11), v, Citizen.PointerValueFloatInitialized(4.0), i, explicit))
record('unused', invoke(get, sphere, f, f, f, f, Citizen.PointerValueIntInitialized(27), integer))
record('missing-shape', invoke(get, -1, Citizen.PointerValueIntInitialized(42), i, v, f, explicit))

local function entity(id, handle)
    record(id, math.type(handle), handle > 0, GetEntityType(handle), GetEntityModel(handle),
        GetEntityCoords(handle), math.floor(GetEntityHeading(handle) + 0.5) % 360)
end
local model = 'blista'
local kind = 'automobile'
local position = vector3(25.25, -50.5, 64.0)
local transform = vector4(25.25, -50.5, 64.0, 60.0)
local car = CreateVehicleServerSetter(model, kind, position, 60.0)
entity('vehicle', car)
entity('vehicle-xyzw', CreateVehicleServerSetter(model, kind, transform))
entity('vehicle-field', CreateVehicleServerSetter(model, kind, {__data = transform}))
entity('vehicle-hash', invoke(0x6ae51d4b, GetHashKey(model), kind, transform, integer))
entity('vehicle-words', CreateVehicleServerSetter(model, kind, 0x41ca0000, 0x424a0000, 0x42800000, 0x42700000))
entity('vehicle-defaults', CreateVehicleServerSetter(model, kind))
entity('object', CreateObjectNoOffset('prop_roadcone02a', position, true, true, false))
entity('object-hash', invoke(0x58040420, GetHashKey('prop_roadcone02a'), position, true, true, false, integer))
entity('ped-field', CreatePed(4, 'a_m_y_skater_01', {__data = transform}, true, true))
record('vehicle-no-player', CreateVehicle(model, position, 60.0, true, true))
record('object-no-player', CreateObject('prop_roadcone02a', position, true, true, false))
record('entity-zone', IsPointInsideColshape(CreateColshapeSphere(position, 1.0), GetEntityCoords(car)))
local pending = CreatePedInsideVehicle(car, 4, 'a_m_y_skater_01', 0, true, true)
record('ped-pending', math.type(pending), pending > 0, DoesEntityExist(pending))

local init = Citizen.PointerValueIntInitialized(11)
record('lights', invoke(0x7c278621, car, f, v, explicit))
record('lights-initialized', invoke(0x7c278621, car, init, v, explicit))
record('lights-missing', invoke(0x7c278621, 0, init, v, explicit))
record('paint', invoke(0x40d82d88, car, v, f, explicit))
record('paint-missing', invoke(0x40d82d88, 0, f, init))
record('extra-paint', invoke(0x80e4659b, car, i, v))
record('primary', invoke(0x1c2b9fef, car, f, i, v))
record('secondary', invoke(0x3ff247a2, car, v, f, i))
record('interior', invoke(0xccff3b6e, car, v))
record('dashboard', invoke(0xa0dbd08d, car, f))
record('smoke', invoke(0x75280015, car, v, f, i))
local red, green, blue = invoke(0xd9319dcb, car, f, i, v)
record('neon', math.type(red), red ~= red, green, type(blue), blue.x ~= blue.x, blue.y, blue.z)
