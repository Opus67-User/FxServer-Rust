local function scalar(value)
    if value ~= value then
        return 'nan'
    end
    return ('%.6f'):format(value)
end

local function describe(value)
    local kind = type(value)
    if kind == 'number' then
        return kind .. ':' .. scalar(value)
    end
    local dimensions = ({vector2 = 2, vector3 = 3, vector4 = 4, quat = 4})[kind]
    if dimensions then
        local components = {}
        for index = 1, dimensions do
            components[index] = scalar(value[index])
        end
        return kind .. ':' .. table.concat(components, ',')
    end
    return kind
end

local function record(case, producer)
    print('[vector-index] ' .. case .. ' ' .. describe(producer()))
end

local function record_error(case, producer)
    if pcall then
        local ok, value = pcall(producer)
        local message = tostring(value):gsub('^.-:%d+: ', ''):gsub(" %(upvalue 'vector'%)$", '')
        print('[vector-index-error] ' .. case .. ' ' .. (ok and describe(value) or message))
    end
end

local vectors = {vector2(11, 22), vector3(11, 22, 33), vector4(11, 22, 33, 44), quat(44, 11, 22, 33)}
local keys = {
    {'negative-wrap', -4294967295.0}, {'float-wrap-fraction', 4294967297.75},
    {'float', 1.0}, {'fraction', 1.5}, {'large', 4294967297},
    {'x', 'x'}, {'y', 'y'}, {'z', 'z'}, {'w', 'w'}, {'r', 'r'}, {'g', 'g'}, {'b', 'b'}, {'a', 'a'},
    {'s', 's'}, {'t', 't'}, {'p', 'p'}, {'q', 'q'}, {'i', 'i'}, {'j', 'j'}, {'k', 'k'},
    {'X', 'X'}, {'numeric-string', '1'}, {'string-zero', '0'}, {'string-three', '3'}, {'string-four', '4'},
    {'string-leading', '01'}, {'string-plus', '+1'}, {'string-trailing', '1 '}, {'empty', ''},
    {'xy', 'xy'}, {'yx', 'yx'}, {'xx', 'xx'}, {'xyz', 'xyz'}, {'zyx', 'zyx'}, {'xyzw', 'xyzw'},
    {'wzyx', 'wzyx'}, {'xxxxx', 'xxxxx'}, {'rgba', 'rgba'}, {'stpq', 'stpq'}, {'xg', 'xg'},
    {'wx', 'wx'}, {'ww', 'ww'}, {'xxxx', 'xxxx'}, {'x-null', 'x\0'}, {'r-null', 'r\0'}, {'rgba-null', 'rgba\0'}, {'long-null', 'x\0longer than four'}, {'xy-null', 'xy\0z'},
    {'fraction-string', ' 1.5 '}, {'hex-string', '0x1'}, {'bad-number-string', '5'},
    {'large-float', 4294967297.0}, {'large-string', '4294967297'}, {'numeric-null', '1\0foo'},
    {'rg', 'rg'}, {'rr', 'rr'}, {'xyzz', 'xyzz'},
    {'axis-null', 'axis\0ignored'}, {'angle-null', 'angle\0ignored'}, {'axis', 'axis'}, {'angle', 'angle'}, {'real', 'real'}, {'imag', 'imag'}, {'imaginary', 'imaginary'},
    {'length', 'length'}, {'normalized', 'normalized'}
}
for dimensions, vector in ipairs(vectors) do
    dimensions = math.min(dimensions + 1, 4)
    local prefix = type(vector)
    for _, key in ipairs(keys) do
        record(prefix .. '.' .. key[1], function() return vector[key[2]] end)
    end
    for index = 1, dimensions do
        record(prefix .. '.index-' .. index, function() return vector[index] end)
    end
    for _, key in ipairs({
        {'zero', 0}, {'past-end', dimensions + 1}, {'negative', -1}, {'float-oob', 9223372036854775808.0},
        {'nan', 0/0}, {'nil', nil}, {'boolean', false}, {'table', {}}
    }) do
        record_error(prefix .. '.' .. key[1], function() return vector[key[2]] end)
    end
    for _, key in ipairs({'x', 'unknown', 1}) do
        record_error(prefix .. '.write-' .. key, function()
            vector[key] = 9
            return vector[key]
        end)
    end
end
for index, q in ipairs({
    quat(1, 0, 0, 0),
    quat(-1, 0, 0, 0),
    quat(0, 0, 1, 0),
    quat(0.5, 0.125, 0.25, 0.5),
    quat(-0.875, 0.125, 0.25, 0.5),
    quat(0.875, 0.125, 0.25, 0.5),
    quat(1.125, 0.125, 0.25, 0.5),
    quat(-1.125, 0.125, 0.25, 0.5)
}) do
    record('quat-axis-' .. index, function() return q.axis end)
    record('quat-angle-' .. index, function() return q.angle end)
end
print('[vector-index] complete')
