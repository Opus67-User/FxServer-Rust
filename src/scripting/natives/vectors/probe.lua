local count = 0

local function check(condition)
    assert(condition, count + 1)
    count = count + 1
end

local function rejects(fn, message)
    local ok, err = pcall(fn)
    check(not ok and tostring(err):find(message, 1, true))
end

check(vec == vector and vec1 == vector1 and vec4 == vector4 and quat == qua)
check(vec(16777217) == 16777216 and math.type(vec(2)) == "float")
check(ivec(16777217) == 16777217 and math.type(ivec(2.5)) == "integer")
check(bvec(0) == false and bvec(-1) == true)
check(ivec1(2.7) == 2 and math.type(ivec1(2.7)) == "float")
check(bvec1(false) == 0 and bvec1({false}) == false)
check(vec2(true) == vec2(1,1))
check(vec3(2) == vec3(2,2,2))
check(ivec3(-2.8, 2.4, true) == vec3(-2, 2, 1))
check(bvec4(vec2(0, -0.5), false, true) == vec4(0,1,0,1))
check(vec3(vec4(1,2,3,4)) == vec3(1,2,3))
check(vec(1, vec2(2,3), {4, "ignored"}) == vec4(1,2,3,4))
check(vec4(quat(4,1,2,3)) == vec4(1,2,3,4))
check(vec(setmetatable({1, 2}, {__len = error, __index = error})) == vec2(1,2))
rejects(function() return vec() end, "vector requires 1 to 4 values")
rejects(function() return vec2({1}) end, "vector2 requires 1 or 2 values")
rejects(function() return vec3(quat()) end, "invalid vector dimensions")
rejects(function() return vec2(1,2,3) end, "bad argument #3")
rejects(function() return vec("2") end, "invalid vector type")
do
    local line = tonumber(select(2, pcall(function() error("") end)):match(":(%d+):")) + 1
    local ok, message = pcall(function() local value = vector3("1", 2, 3) return value end)
    check(not ok and message:find(":" .. line .. ": bad argument #1 to 'vector3'", 1, true))
    ok, message = pcall(function() local value = vector3(1, 2, 3) + {} return value end)
    check(not ok and message:find(":" .. (line + 2) .. ": attempt to", 1, true))
end
rejects(function() return vec({1,vec2(1)}) end, "invalid vector type")

local q = quat(4,1,2,3)
check(quat() == quat(1,0,0,0))
check(quat(q, false) == q and quat(vec3(1,2,3),4) == q)
check(quat(4,1,"2","3",false) == q)
check(quat(vec3(0)) == quat())
check(quat(vec3(0), vec3(3)) == quat())
check(quat(vec3(1,0,0), vec3(-1,0,0)) == quat(0,0,1,0))
local rotation = quat(90, vec3(0,0,1))
check(#(rotation - quat(vec3(0,0,math.pi / 2))) < 1e-5)
check(#(rotation - quat(vec3(2,0,0), vec3(0,3,0))) < 1e-5)
check(math.abs(quat(90, vec3(0,0,2)).z - math.sqrt(2)) < 1e-5)
rejects(function() return quat(1,2) end, "bad argument #4")
rejects(function() return quat(false) end, "number, vector3, or matrix expected")
rejects(function() return quat(vec3(0),nil) end, "{euler}, {from, to}, or {xyz, w} expected")

local v = vec2(1,2)
check(getmetatable(v) == nil)
check(rawlen(v) == v.n and v.dim == 2 and #v ~= 2)
check(rawget(q,1) == 1 and rawget(q,"w") == 4 and rawget(q,"axis") == nil)
check(rawget(v,0) == nil and rawget(v,"xy") == nil and rawget(v,"n") == 2)
check(select("#",next(v,2)) == 1 and next(v,2) == nil)
check(next(v, "1") == nil and next(v,-0.5) == nil and next(v,1.9) == 2)
check(next(v,0/0) == 1 and next(v,4294967296) == 4294967297)
for _, iterator in ipairs({pairs,each}) do
    local fn,state,key = iterator(q)
    check(fn == next and state == q and key == nil)
    local sum = 0
    for i,component in iterator(q) do
        sum = sum + i * component
    end
    check(sum == 30)
end
rejects(function() for _ in ipairs(v) do end end, "table expected, got vector")
check(select("#", each(setmetatable({}, {__iter = function() return next, {}, nil end}))) == 4)
check(select("#", pairs(setmetatable({}, {__pairs = function() return next, {}, nil, 1 end}))) == 3)
check(select(2, ipairs(setmetatable({}, {__ipairs = function() return next, 42, 0 end}))) == 42)

check((v .. true) == vec3(1,2,1))
check(((v .. false) .. true) == vec4(1,2,0,1))
check((v .. 1) == tostring(v) .. "1")
check((v .. v) == tostring(v) .. tostring(v))
check(("\0\255" .. v .. "\0") == "\0\255" .. tostring(v) .. "\0")
rejects(function() return q .. true end, "attempt to concatenate a boolean value")
rejects(function() return v .. {} end, "attempt to concatenate a table value")

local object = {}
local mt = {__metatable = false}
setmetatable(object,mt)
for _, key in ipairs({"add","sub","mul","div","mod","pow","idiv","band","bor","bxor","shl","shr","concat"}) do
    mt["__"..key] = function(a,b)
        assert(a == v and b == object)
        return key, false
    end
end
check(v + object == "add" and v - object == "sub" and v * object == "mul")
check(v / object == "div" and v % object == "mod" and v ^ object == "pow")
check(v // object == "idiv" and v & object == "band" and v | object == "bor")
check(v ~ object == "bxor" and v << object == "shl" and v >> object == "shr")
check((v .. object) == "concat")
mt.__concat = function(a,b) return a == object and b == v end
check((object .. v) == true)
mt.__add = setmetatable({}, {__call = function(_, a,b) return a == v and b == object end})
check(v + object == true)
mt.__add = function() error(object) end
local ok, err = pcall(function() return v + object end)
check(not ok and err == object)
local step = ipairs(v)
check(select(2,step({11},0)) == 11)
return count
