local allocate = ...
local polygon, vertices = {}, setmetatable({}, { __mode = "k" })
local vec3, cross, dot, norm = vec3, cross, dot, norm
local type, integer, abs, error = type, math.tointeger, math.abs, error
local epsilon = 2 ^ -23

local function wrap(points)
    local result = allocate()
    vertices[result] = points
    return result
end

function polygon.new(points)
    if points == nil then return wrap({}) end
    if type(points) ~= "table" then error("bad argument #1 to 'new' (table)", 2) end
    local copy = {}
    for i = 1, #points do
        local point = points[i]
        if type(point) ~= "vector3" then error("Invalid table index: " .. i .. " for vector3", 2) end
        copy[i] = point
    end
    return wrap(copy)
end

function polygon.__index(self, key)
    if type(key) == "number" then return vertices[self][key] end
    return polygon[key]
end

function polygon.__newindex(self, key, value)
    local points = vertices[self]
    local index = integer(key)
    if not index or index < 1 or index > #points + 1 then error("Invalid Polygon index", 2) end
    if type(value) ~= "vector3" then error("vector3 expected", 2) end
    points[index] = value
end

function polygon.__len(self)
    return #vertices[self]
end

function polygon.__tostring(self)
    return "Polygon<" .. #self .. ">"
end

local function next_point(self, index)
    index = index + 1
    if index <= #self then return index, self[index] end
end

function polygon.__pairs(self)
    return next_point, self, 0
end

function polygon.__mul(rotation, self)
    if type(rotation) ~= "quat" then error("quat expected", 2) end
    local points, result = vertices[self], {}
    for i = 1, #points do result[i] = rotation * points[i] end
    return wrap(result)
end

function polygon.__add(self, offset)
    local points, result = vertices[self], {}
    for i = 1, #points do result[i] = points[i] + offset end
    return wrap(result)
end

function polygon.__sub(self, offset)
    return self + (-offset)
end

function polygon.centroid(self)
    local points, sum = vertices[self], vec3(0)
    for i = 1, #points do sum = sum + points[i] end
    if #points == 0 then return sum end
    return sum / #points
end

local function normal(points)
    local first = points[2] - points[1]
    for i = 3, #points do
        local n = cross(first, points[i] - points[1])
        if dot(n, n) > 0 then return norm(n) end
    end
    return vec3(0, 0, 1)
end

function polygon.isPlanar(self, tolerance)
    local points = vertices[self]
    if #points < 4 then return #points > 0 end
    local n = normal(points)
    for i = 4, #points do
        local distance = dot(n, points[i] - points[1])
        if distance * distance > (tolerance or epsilon) then return false end
    end
    return true
end

function polygon.contains(self, point, thickness)
    local points = vertices[self]
    if type(point) ~= "vector3" then error("vector3 expected", 2) end
    if #points < 3 then return false end
    local n = normal(points)
    if abs(dot(n, point - points[1])) > 2 * abs(thickness or epsilon) then return false end
    local u = norm(points[2] - points[1])
    local v = cross(n, u)
    local last = points[#points] - point
    local x, y = dot(u, last), dot(v, last)
    local inside = false
    for i = 1, #points do
        local relative = points[i] - point
        local next_x, next_y = dot(u, relative), dot(v, relative)
        if (y > 0) ~= (next_y > 0) and x + (next_x - x) * y / (y - next_y) > 0 then
            inside = not inside
        end
        x, y = next_x, next_y
    end
    return inside
end

return {
    polygon = polygon,
    vec = vec, vec2 = vec2, vec3 = vec3, vec4 = vec4, quat = quat,
    pi = math.pi, tointeger = integer, dot = dot, cross = cross, normalize = norm,
    length = function(value) return #value end,
    distance = function(a, b) return #(a - b) end,
}
