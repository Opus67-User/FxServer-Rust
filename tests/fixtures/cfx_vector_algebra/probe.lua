local function number(value)
    if value ~= value then
        return 'nan'
    elseif value == math.huge then
        return 'inf'
    elseif value == -math.huge then
        return '-inf'
    elseif value == 0 then
        value = 0
    end
    return string.format('%.5f', value)
end

local function emit(label, value)
    local kind = type(value)
    local result
    if kind == 'vector2' then
        result = {number(value.x), number(value.y)}
    elseif kind == 'vector3' then
        result = {number(value.x), number(value.y), number(value.z)}
    elseif kind == 'vector4' or kind == 'quat' then
        result = {number(value.x), number(value.y), number(value.z), number(value.w)}
    else
        result = {number(value)}
    end
    print('[vector-algebra] ' .. label .. ' ' .. kind .. ' ' .. table.concat(result, ','))
end

local operators = {
    {'add', function(a, b) return a + b end, 2},
    {'sub', function(a, b) return a - b end, 2},
    {'mul', function(a, b) return a * b end, 2.5},
    {'div', function(a, b) return a / b end, 2.5},
    {'pow', function(a, b) return a ^ b end, 2},
    {'mod', function(a, b) return a % b end, 2.5},
    {'idiv', function(a, b) return a // b end, 2.5},
    {'band', function(a, b) return a & b end, 2},
    {'bor', function(a, b) return a | b end, 2},
    {'bxor', function(a, b) return a ~ b end, 2},
    {'shl', function(a, b) return a << b end, 2},
    {'shr', function(a, b) return a >> b end, 2},
}
local v2 = vector2(4, 5)
local v3 = vector3(4, 5, 6)
local v4 = vector4(4, 5, 6, 7)
local q = quat(1, 2, 3, 4)
local r = quat(2, 5, 7, 11)
for index, operator in ipairs(operators) do
    local name, apply, scalar = operator[1], operator[2], operator[3]
    emit(name .. '-vec2', apply(v2, vector2(2, 3)))
    emit(name .. '-vec3', apply(v3, vector3(2, 3, 4)))
    emit(name .. '-vec4', apply(v4, vector4(2, 3, 4, 5)))
    emit(name .. '-scalar-right', apply(v3, scalar))
    if index <= 4 then
        emit(name .. '-scalar-left', apply(scalar, v3))
    end
end

emit('negate-vec2', -v2)
emit('negate-vec3', -v3)
emit('negate-vec4', -v4)
emit('mag-vec2', #v2)
emit('mag-vec3', #v3)
emit('mag-vec4', #v4)
emit('mod-signed', vector4(-5.5, 5.5, -5.5, 5.5) % vector4(2, -2, -2, 2))
emit('idiv-signed', vector4(-5.5, 5.5, -5.5, 5.5) // vector4(2, -2, -2, 2))
emit('mod-zero', v2 % 0)
emit('idiv-zero', v2 // 0)
emit('bit-fraction', vector4(1.7, -1.7, 0.5, -0.5) & 7)
emit('bit-integer-precision', vector4(1, 3, 5, 7) & 16777217)
emit('bit-nonfinite', vector2(0/0, 1/0) | 7)
emit('shift-width', vector4(1, 1, 1, 1) << vector4(31, 32, 63, 64))
emit('shift-signed', vector4(-2, -2, -2, -2) >> vector4(1, -1, 31, 32))
emit('shift-fraction', vector4(1, 1, 1, 1) << vector4(1.7, -1.7, 64, 65.1))
emit('shift-negative', v4 << -1)

emit('quat-add', q + r)
emit('quat-sub', q - r)
emit('quat-mul', q * r)
emit('quat-mul-reversed', r * q)
emit('quat-scalar-add', 2 + q)
emit('quat-scalar-sub', 2 - q)
emit('quat-scalar-mul', 2.5 * q)
emit('quat-mul-scalar', q * 2.5)
emit('quat-scalar-div', 2 / q)
emit('quat-div-scalar', q / 2)
emit('quat-power-two', q ^ 2)
emit('quat-power-half', q ^ 0.5)
emit('quat-power-negative', q ^ -1.75)
emit('quat-power-zero', q ^ 0)
emit('quat-power-tiny', q ^ 0.00000001)
emit('quat-power-zero-base', quat(0, 0, 0, 0) ^ 2)
emit('quat-power-real-base', quat(2, 0, 0, 0) ^ 0.5)
emit('quat-power-negative-real-base', quat(-2, 0, 0, 0) ^ 0.5)
emit('quat-power-negative-small-angle', quat(-1, 0.1, 0, 0) ^ 0.5)
emit('quat-negate', -q)
emit('quat-mag', #q)
emit('quat-vec3', q * v3)
emit('vec3-quat', v3 * q)
emit('quat-vec4', q * v4)
emit('vec4-quat', v4 * q)
local quarter_turn = quat(math.sqrt(0.5), 0, 0, math.sqrt(0.5))
emit('quat-quarter-turn', quarter_turn * vector3(1, 0, 0))
emit('quat-quarter-turn-reversed', vector3(1, 0, 0) * quarter_turn)

if pcall then
    local unsupported = {
        {'mixed-sizes', function() return v2 + v3 end},
        {'string-right', function() return v2 + '2' end},
        {'string-left', function() return '2' * v2 end},
        {'power-scalar-left', function() return 2 ^ v2 end},
        {'mod-scalar-left', function() return 2 % v2 end},
        {'idiv-scalar-left', function() return 2 // v2 end},
        {'quat-add-scalar-right', function() return q + 2 end},
        {'quat-sub-scalar-right', function() return q - 2 end},
        {'quat-div-quat', function() return q / q end},
        {'quat-mul-vec2', function() return q * v2 end},
        {'quat-add-vec4', function() return q + v4 end},
        {'bit-scalar-left', function() return 2 & v2 end},
        {'bit-float', function() return v2 & 2.0 end},
        {'bit-quat', function() return q & 2 end},
        {'bit-not', function() return ~v2 end},
    }
    for _, case in ipairs(unsupported) do
        local ok, value = pcall(case[2])
        local result = ok and tostring(value) or tostring(value):match('attempt to perform .- on a vector value')
        print('[vector-algebra-error] ' .. case[1] .. ' ' .. tostring(result))
    end
    print('[vector-algebra-error] complete')
end

print('[vector-algebra] complete')
