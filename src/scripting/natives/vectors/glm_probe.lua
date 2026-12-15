local calls = 0
local function check(condition)
    calls = calls + 1
    assert(condition, "glm case " .. calls)
end

local builtin = require
check(package == nil and glm == nil)
local ok, failure = pcall(builtin, "../../outside")
check(not ok and failure:find("module '../../outside' not found", 1, true))
local g = builtin("glm")
check(g == glm and g == builtin("glm"))
check(select("#", builtin("glm")) == 1)
check(g.vec3 == vec3 and g.quat == quat)
check(g.tointeger("12") == 12 and g.tointeger(1.9) == nil)

local function load_zone_module()
    local saved = require
    local require = function(name)
        local found, module = pcall(saved, name)
        if found then return module end
        error(module)
    end
    return require("glm").polygon
end
local polygon = load_zone_module()
local points = {vec3(0), vec3(3,0,0), vec3(3,1,0), vec3(0,5,0)}
local p = polygon.new(points)
points[2] = vec3(20)
check(type(p) == "userdata" and #p == 4 and tostring(p) == "Polygon<4>")
check(p[2] == vec3(3,0,0) and p[0] == nil and p[5] == nil)
check(p:isPlanar() and p:centroid() == vec3(1.5,1.5,0))
check(p:contains(vec3(1,1,0)) and not p:contains(vec3(2,4,0)))
check(p:contains(vec3(0,1,0)) and not p:contains(vec3(3,1,0)))
check(not p:contains(vec3(1,1,0.001)))
check(polygon.contains(p, vec3(1,1,-2.5), 5 / 4))
check(not polygon.contains(p, vec3(1,1,2.51), 5 / 4))

local corners = {vec3(3,1,0), vec3(-3,1,0), vec3(-3,-1,0), vec3(3,-1,0)}
local box = quat(90,vec3(0,0,1)) * polygon.new(corners) + vec3(5,6,7)
check(#(box:centroid() - vec3(5,6,7)) < 0.00001)
check(box:contains(vec3(5,8,7)) and not box:contains(vec3(7,6,7)))
check(box:contains(vec3(5,8,8.5), 1) and not box:contains(vec3(5,8,9.5), 1))
local count = 0
for i, vertex in pairs(box) do
    count = count + i
    check(vertex == box[i])
end
check(count == 10)
p[4] = vec3(0,5,1)
check(not p:isPlanar())
check(not pcall(polygon.new, {vec2(1,2)}))
check(not pcall(function() p[0] = vec3(0) end))
local empty = polygon.new()
check(empty:centroid() == vec3(0) and not empty:isPlanar() and not empty:contains(vec3(0)))
local concave = polygon.new({vec3(0), vec3(4,0,0), vec3(4,4,0), vec3(2,2,0), vec3(0,4,0)})
check(not concave:contains(vec3(2,3,0)) and concave:contains(vec3(3,1,0)))
local vertical = polygon.new({vec3(1,0,0), vec3(1,4,0), vec3(1,4,4), vec3(1,0,4)})
check(vertical:contains(vec3(1,2,2)) and not vertical:contains(vec3(3,2,2), 0.5))
return calls
