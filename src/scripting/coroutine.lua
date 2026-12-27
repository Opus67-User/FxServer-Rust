local library, error_value, native_resume = ...
local create, resume, status, close = library.create, library.resume, library.status, library.close
local type, raise = type, error

local function start(callback, name)
    if type(callback) ~= "function" then
        raise("bad argument #1 to '" .. name .. "' (function expected, got " .. type(callback) .. ")", 3)
    end
    return create(callback)
end

local function unwrap(thread, ok, ...)
    if ok then return ... end
    local message = error_value((...))
    if status(thread) == "dead" then close(thread) end
    raise(message, 2)
end

function library.create(callback)
    local thread = start(callback, "create")
    return thread
end

library.resume = native_resume(error_value, resume)

function library.wrap(callback)
    local thread = start(callback, "wrap")
    return function(...)
        return unwrap(thread, resume(thread, ...))
    end
end
