local function report(id, ...)
    local values = table.pack(...)
    local fields = {}
    for i = 1, values.n do
        local value = values[i]
        fields[i] = (math.type(value) or type(value)) .. ':' .. tostring(value)
    end
    print(('colshape-parity %s %d %s'):format(id, values.n, table.concat(fields, '|')))
end

local triangle = {0, 0, 6, 0, 0, 6}
local rows = {
    {'circle', CreateColshapeCircle, GetColshapeCircleData, IsColshapeCircle, {1.0, 2.0, 5.0}, {4.0, 6.0, 100.0}, {4.125, 6.0, 0.0}},
    {'cuboid', CreateColshapeCuboid, GetColshapeCuboidData, IsColshapeCuboid, {1.0, 2.0, 3.0, 4.0, 6.0, 8.0}, {3.0, 5.0, 7.0}, {3.0, 5.0, 7.125}},
    {'cylinder', CreateColshapeCylinder, GetColshapeCylinderData, IsColshapeCylinder, {1.0, 2.0, 3.0, 5.0, 8.0}, {4.0, 6.0, -1.0}, {4.0, 6.0, -1.125}},
    {'polygon', CreateColshapePolygon, GetColshapePolygonData, IsColshapePolygon, {2.0, 4.0, triangle}, {1.0, 1.0, 4.0}, {3.0, 3.0, 4.0}},
    {'rectangle', CreateColshapeRectangle, GetColshapeRectangleData, IsColshapeRectangle, {1.0, 2.0, 3.0, 8.0, 2.0, math.pi / 2}, {1.0, 5.0, 100.0}, {3.0, 2.0, 0.0}},
    {'sphere', CreateColshapeSphere, GetColshapeSphereData, IsColshapeSphere, {1.0, 2.0, 3.0, 5.0}, {1.0, 5.0, 7.0}, {1.0, 5.0, 7.125}},
}

for _, row in ipairs(rows) do
    local name, create, get, matches, args, inside, outside = table.unpack(row)
    local id = create(table.unpack(args))
    report(name .. '-create', id)
    report(name .. '-exists', DoesColshapeExist(id), matches(id), matches(-1))
    report(name .. '-data', get(id))
    report(name .. '-missing-data', get(-1))
    report(name .. '-inside', IsPointInsideColshape(id, table.unpack(inside)))
    report(name .. '-outside', IsPointInsideColshape(id, table.unpack(outside)))
end

report('wrong-type-data', GetColshapeSphereData(0))
report('type-defaults', IsColshapeEntityTypeSet(0, -1), IsColshapeEntityTypeSet(0, 0), IsColshapeEntityTypeSet(0, 63), IsColshapeEntityTypeSet(0, 64))
report('set-type', SetColshapeEntityType(0, 63, false))
SetColshapeEntityType(0, 64, false)
report('type-filter', IsColshapeEntityTypeSet(0, 63), IsColshapeEntityTypeSet(0, 64), IsColshapeEntityTypeSet(-1, 0))
SetColshapeEntityType(0, 63, true)
report('type-reenable', IsColshapeEntityTypeSet(0, 63))
report('invalid-geometry', CreateColshapeSphere(0.0, 0.0, 0.0, -1.0), CreateColshapeCircle(math.huge, 0.0, 1.0), CreateColshapeCircle(0/0, 0.0, 1.0))
report('polygon-invalid', CreateColshapePolygon(0.0, 1.0, {0, 0, 1, 1}), CreateColshapePolygon(0.0, 1.0, nil), CreateColshapePolygon(0.0, 1.0, {[3] = 1}))
report('polygon-prefix', CreateColshapePolygon(0.0, 1.0, {0, 0, 6, 0, 0, 6, 'invalid', 0}))
report('circle-zero', CreateColshapeCircle(), IsPointInsideColshape(0, 1.0, 2.0, math.huge))
report('delete', DeleteColshape(0), DoesColshapeExist(0), DeleteColshape(0))
report('id-reuse', CreateColshapeSphere(0.0, 0.0, 0.0, 0.0), IsColshapeSphere(0))
report('raw-boolean', Citizen.InvokeNative(0x9a2ec46d, 0), Citizen.InvokeNative(0x9a2ec46d, 0, Citizen.ResultAsInteger()))
local output = Citizen.PointerValueFloat()
report('raw-pointer', Citizen.InvokeNative(0x83b79cda, 2, output, output, output, output, output))
report('raw-pointer-explicit', Citizen.InvokeNative(0xff94c6db, 0, output, output, output, output, Citizen.ReturnResultAnyway()))
report('raw-pointer-initialized', Citizen.InvokeNative(0x1dc0d547, -1, Citizen.PointerValueFloatInitialized(4.0), output, output))
local raw = Citizen.InvokeNative
local integer = Citizen.ResultAsInteger()
local explicit = Citizen.ReturnResultAnyway()
local packed_triangle = string.char(0x96, 0, 0, 6, 0, 0, 6)
local hash_rows = {
    {'circle', 0xb9c5ac6d, 0x1dc0d547, 0xaaeb581a, {1.0, 2.0, 5.0}, 3},
    {'cuboid', 0x79ae8777, 0x9d0bc07c, 0x80a7b8df, {1.0, 2.0, 3.0, 4.0, 6.0, 8.0}, 6},
    {'cylinder', 0x59ad59ac, 0x83b79cda, 0xa9cc9f3d, {1.0, 2.0, 3.0, 5.0, 8.0}, 5},
    {'polygon', 0x1b055f04, 0xcd8bfe8d, 0x91e01b1e, {2.0, 4.0, packed_triangle, #packed_triangle}, 2},
    {'rectangle', 0x58c3f669, 0xed8b05df, 0xae0f25ea, {1.0, 2.0, 3.0, 8.0, 2.0, math.pi / 2}, 6},
    {'sphere', 0xb6710acb, 0xff94c6db, 0xc53e0758, {1.0, 2.0, 3.0, 5.0}, 4},
}
for _, row in ipairs(hash_rows) do
    local name, create, get, matches, args, outputs = table.unpack(row)
    args[#args + 1] = integer
    local id = raw(create, table.unpack(args))
    report('hash-' .. name .. '-create', id, raw(matches, id), DoesColshapeExist(id))
    local slots = {explicit}
    for i = 1, outputs do slots[i + 1] = output end
    report('hash-' .. name .. '-data', raw(get, id, table.unpack(slots)))
end
report('hash-contains', raw(0x324dcfa6, 3, 1.0, 1.0, 3.0), raw(0x324dcfa6, 3, 1.0, 1.0, 5.0))
report('hash-filter-set', raw(0xb3a4d128, 5, 6, false), raw(0xb5b22c62, 5, 6, integer))
report('hash-delete', raw(0x16b9f12b, 3, Citizen.ResultAsLong()), raw(0x9a2ec46d, 3))
report('integer-float-slots', GetColshapeCircleData(CreateColshapeCircle(1065353216, 1073741824, 1084227584)))
report('zero-float-slots', GetColshapeCircleData(CreateColshapeCircle(0.0, -0.0, -0.0)))
report('metafield-id', DoesColshapeExist(setmetatable({}, {__data = function() return 0 end})))
report('filter-word-slot', SetColshapeEntityType(5, 6, 256), IsColshapeEntityTypeSet(5, 6))
report('filter-nonzero-slot', SetColshapeEntityType(5, 6, 2), IsColshapeEntityTypeSet(5, 6))
report('complete')
