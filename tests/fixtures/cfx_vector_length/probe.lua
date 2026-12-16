local function f32(value)
    return (string.unpack('<f', string.pack('<f', value)))
end

local function record(size, position, small, vector)
    local x, y = vector.x, vector.y
    local z = size >= 3 and vector.z or 0
    local w = size == 4 and vector.w or 0
    local a, b, c, d = f32(x*x), f32(y*y), f32(z*z), f32(w*w)
    local linear = f32(f32(f32(a + b) + c) + d)
    local paired = f32(f32(a + b) + f32(c + d))
    print(string.format('VECTOR_LENGTH %d %d %.2f len=%.17g dot=%.17g linear=%.17g paired=%.17g',
        size, position, small, #vector, dot(vector, vector),
        f32(math.sqrt(linear)), f32(math.sqrt(paired))))
end

for _, small in ipairs({ 0.49, 0.5, 0.69, 0.7, 0.71, 0.75 }) do
    record(2, 1, small, vector2(3000, small))
    record(3, 1, small, vector3(3000, small, small))
    record(3, 3, small, vector3(small, small, 3000))
    record(4, 1, small, vector4(3000, 0, small, small))
    record(4, 2, small, vector4(small, 3000, 0, small))
    record(4, 3, small, vector4(small, small, 3000, 0))
end
