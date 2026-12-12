local charge_source, check_budget, source_limit, traceback, error_value = ...
local base_load, protected, extended = load, pcall, xpcall
local type, tostring, find, raise = type, tostring, string.find, error
local integer = math.tointeger

local function checked(ok, ...)
    check_budget()
    if not ok then return false, error_value(...) end
    return true, ...
end

function pcall(...)
    return checked(protected(...))
end

function xpcall(fn, handler, ...)
    if type(handler) ~= "function" then
        raise("bad argument #2 to 'xpcall' (function expected, got " .. type(handler) .. ")", 2)
    end
    local function on_error(message)
        check_budget()
        return handler(error_value(message))
    end
    return checked(extended(fn, on_error, ...))
end

debug = {}
function debug.traceback(message, level)
    if message ~= nil and type(message) ~= "string" and type(message) ~= "number" then
        return message
    end
    level = level == nil and 1 or integer(level)
    if not level then raise("bad argument #2 to 'traceback' (integer expected)", 2) end
    local trace = traceback(level < 0 and 1 or level + 1)
    if message == nil then return trace end
    return tostring(message) .. "\n" .. trace
end

function load(source, name, mode, ...)
    if mode ~= nil then
        if type(mode) == "number" then mode = tostring(mode) end
        if type(mode) ~= "string" then raise("load mode must be a string", 2) end
        local text_at = find(mode, "t", 1, true)
        local zero_at = find(mode, "\0", 1, true)
        if not text_at or (zero_at and zero_at < text_at) then
            return nil, "attempt to load a text chunk (mode is '" .. mode .. "')"
        end
    end
    if type(source) == "function" then
        local total, failed, failure = 0, false
        local function read()
            local ok, chunk = protected(source)
            check_budget()
            if not ok then
                failed, failure = true, error_value(chunk)
                return nil
            end
            if chunk == nil then return nil end
            if type(chunk) == "number" then chunk = tostring(chunk) end
            if type(chunk) ~= "string" then
                failed, failure = true, "reader function must return a string"
                return nil
            end
            total = total + #chunk
            if total > source_limit then
                failed, failure = true, "Lua source exceeds the byte limit"
                return nil
            end
            charge_source(#chunk)
            return chunk
        end
        local fn, message = base_load(read, name, "t", ...)
        check_budget()
        if failed then return nil, failure end
        if fn then return fn end
        return nil, message
    end
    if type(source) == "number" then source = tostring(source) end
    if type(source) ~= "string" then raise("load expects source text or a reader", 2) end
    if #source > source_limit then return nil, "Lua source exceeds the byte limit" end
    charge_source(#source)
    return base_load(source, name, "t", ...)
end
