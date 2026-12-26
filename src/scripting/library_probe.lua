local function show(value)
    if math.type(value) == 'float' then return ('%.17g'):format(value) .. 'f' end
    return tostring(value)
end

local function check(source, ...)
    local expected, actual = table.pack(...), table.pack(pcall(assert(load(source, '=t'))))
    local texts = {}
    for i = 2, actual.n do texts[i - 1] = show(actual[i]) end
    for i = 1, math.max(expected.n, actual.n - 1) do
        assert(texts[i] == expected[i],
            source .. ': expected ' .. tostring(expected[i]) .. ', got ' .. tostring(texts[i]))
    end
end

check('return math.round(2.5), math.round(-2.5), math.nearbyint(2.5), math.trunc(-2.5)', '3f', '-3f', '2f', '-2f')
check('return math.erf(0.5), math.gamma(2.5), math.lgamma(-2.5)',
    '0.52049987781304652f', '1.329340388179137f', '-0.056243716497674054f')
check('return math.hypot("3", 2), math.nextafter(3, -2), math.scalbn(3, -2)',
    '3.6055512754639891f', '2.9999999999999996f', '0.75f')
check('return math.clamp(5, 1, 3), math.clamp(5.5, 1.0, 3.0)', '3f', '3f')
check('return math.clamp(vec3(5, 0, 2), vec3(1, 1, 1), vec3(3, 3, 3))', 'vec3(3.000000, 1.000000, 2.000000)')
check('return math.clamp(5.5, 1, 3)', 't:1: number or vector expected')
check('return math.cbrt()', "t:1: bad argument #1 to 'cbrt' (number expected, got no value)")
check('return math.scalbn(1, 2.5)', "t:1: bad argument #2 to 'scalbn' (number has no integer representation)")

check('local x = 5; local f = function() return x end; return debug.getupvalue(f, 1)', 'x', '5')
check('return debug.getupvalue(print, 1)', "t:1: bad argument #1 to 'getupvalue' (Lua function expected)")
check('return debug.getupvalue(pairs, 1)', "t:1: bad argument #1 to 'getupvalue' (Lua function expected)")
check('return debug.getmetatable("").__index == string, debug.getmetatable(5)', 'true', 'nil')
check('return debug.setmetatable(setmetatable({}, {__metatable = 1}), {__index = {a = 5}}).a', '5')

check('local s = ""; do local a <close> = defer(function(_, e) s = s .. "a" .. tostring(e) end) end; return s', 'anil')
check('local s; pcall(function() local a <close> = defer(function(_, e) s = e end); error("bad", 0) end); return s', 'bad')
check('return scrub(5, "x", {}, print, true)', '5', 'x', 'nil', 'nil', 'true')
check('return utf8.len16("a\u{E9}\u{1F600}"), utf8.len16("\\xff"), utf8.len16("abcd", 2, 3)', '4', '-1', '2')
check('return utf8.len16("abcd", 9)', "t:1: bad argument #2 to 'len16' (initial position out of bounds)")
check('return string.strconcat("a", 5, 1.5), string.tostringall(nil, 1)', 'a51.5', 'nil', '1')
check('return os.setlocale("hu"), os.execute(), os.deltatime(5, 1)', 'hu', 'true', '4')
check('return os.execute("exit 0")', 'nil', 'Permission denied', '13')

M = mat2(vec2(1, 2), vec2(3, 4))
N = mat2x3(vec3(1, 2, 3), vec3(4, 5, 6))
Q = mat3x2(vec2(1, 2), vec2(3, 4), vec2(5, 6))
F = mat4(vec4(1, 2, 3, 4), vec4(0, 1, 4, 2), vec4(5, 6, 0, 1), vec4(1, 0, 0, 1))
check('return type(M), #N, rawlen(Q)', 'matrix', '2', '3')
check('return M * vec2(1, 2), vec2(1, 2) * M', 'vec2(7.000000, 10.000000)', 'vec2(5.000000, 11.000000)')
check('return N * vec2(1, 2), vec3(1, 2, 3) * N', 'vec3(9.000000, 12.000000, 15.000000)', 'vec2(14.000000, 32.000000)')
check('return F * vec3(1, 2, 3)', 'vec3(17.000000, 22.000000, 11.000000)')
check('return vec3(1, 2, 3) * F', 'vec4(18.000000, 16.000000, 18.000000, 2.000000)')
check('return Q * N', 'mat2x2((22.000000, 28.000000), (49.000000, 64.000000))')
check('return M / M, 2 / M', 'mat2x2((1.000000, 0.000000), (0.000000, 1.000000))',
    'mat2x2((2.000000, 1.000000), (0.666667, 0.500000))')
check('return M * N', 't:1: attempt to perform unsupported operation on a matrix value')
check('return M == mat2({1, 2}, {3, 4}), M == N', 'true', 'false')
check('return M[1.5], M()', 'vec2(1.000000, 2.000000)', 'vec2(1.000000, 2.000000)', 'vec2(3.000000, 4.000000)')
check('return M.x', 't:1: attempt to index a matrix value')
check('local m = mat2(1); m[3] = vec2(1, 2); return m', 'mat3x2((1.000000, 0.000000), (0.000000, 1.000000), (1.000000, 2.000000))')
check('local n = 0; for i, v in pairs(M) do n = n + i * v.y end; return n', '10f')
check('return mat3(N)', 'mat3x3((1.000000, 2.000000, 3.000000), (4.000000, 5.000000, 6.000000), (0.000000, 0.000000, 1.000000))')
check('return mat(vec2(1, 2))', 't:1: invalid matrix structure')
check('return quat(mat3(quat(0.7071068, 0.7071068, 0, 0)))', 'quat(0.707107, {0.707107, 0.000000, 0.000000})')
check('return inv(M)', 'mat2x2((-2.000000, 1.000000), (1.500000, -0.500000))')
