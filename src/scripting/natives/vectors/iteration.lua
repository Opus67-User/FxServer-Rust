local is_vector, advance, metafield, is_matrix, advance_column = ...
local base_type, base_next, base_ipairs = type, next, ipairs
local base_rawget, base_rawlen, base_getmetatable = rawget, rawlen, getmetatable
local raise, select, integer = error, select, math.tointeger

local function vector(value)
    return base_type(value) == "userdata" and is_vector(value)
end

local function matrix(value)
    return base_type(value) == "userdata" and is_matrix(value)
end

local function columns(value, key)
    local index, column = advance_column(value, key)
    if index == nil then return nil end
    return index, column
end

local function iterate(value, key, ...)
    if base_type(value) ~= "userdata" then return base_next(value, key, ...) end
    if is_matrix(value) then return columns(value, key) end
    if not is_vector(value) then return base_next(value, key, ...) end
    local index, component = advance(value, key, false)
    if index == nil then return nil end
    return index, component
end

next = iterate

local function traversal(name, ...)
    if select("#", ...) == 0 then raise("bad argument #1 to '" .. name .. "' (value expected)", 3) end
    local value = ...
    local method
    if name == "each" then method = metafield(value, "__iter") end
    if method == nil then method = metafield(value, "__pairs") end
    if method == nil then return iterate, value, nil end
    local fn, state, first, close = method(value)
    if name == "each" then return fn, state, first, close end
    return fn, state, first
end

function pairs(...) return traversal("pairs", ...) end
function each(...) return traversal("each", ...) end

local function raw_iterator(value, key)
    local index = integer(key)
    if not index then
        raise("bad argument #2 to 'for iterator' (number has no integer representation)", 2)
    end
    if vector(value) then
        raise("bad argument #1 to 'for iterator' (table expected, got vector)", 2)
    end
    local element = base_rawget(value, index + 1)
    if element == nil then return nil end
    return index + 1, element
end

function ipairs(...)
    local value = ...
    if vector(value) then return raw_iterator, value, 0 end
    if matrix(value) then return columns, value, nil end
    local method = metafield(value, "__ipairs")
    if method == nil then return base_ipairs(...) end
    local fn, state, first = method(value)
    return fn, state, first
end

function rawlen(...)
    local value = ...
    if vector(value) then return value.n end
    if matrix(value) then return #value end
    return base_rawlen(...)
end

function rawget(...)
    local value, key = ...
    if not vector(value) then
        if matrix(value) then return nil end
        return base_rawget(...)
    end
    if select("#", ...) < 2 then raise("bad argument #2 to 'rawget' (value expected)", 2) end
    if base_type(key) == "string" and #key == 1 then return value[key] end
    if base_type(key) == "number" then
        local _, result = advance(value, key, true)
        return result
    end
    return nil
end

function getmetatable(...)
    local value = ...
    if vector(value) or matrix(value) then return nil end
    return base_getmetatable(...)
end
