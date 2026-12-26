local library, coroutines, detached, finish, error_value = ...
local create, resume, status, close = library.create, library.resume, library.status, library.close
local type, raise = type, error
setmetatable(coroutines, {__mode = "k"})

local function start(callback, name)
    if type(callback) ~= "function" then
        raise("bad argument #1 to '" .. name .. "' (function expected, got " .. type(callback) .. ")", 3)
    end
    local thread = create(callback)
    coroutines[thread] = true
    return thread
end

local function results(thread, ok, ...)
    if detached[thread] and status(thread) == "dead" then
        detached[thread] = nil
        finish(thread, ok, ...)
        return true
    end
    if ok then return true, ... end
    return false, error_value((...))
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

function library.resume(thread, ...)
    if type(thread) ~= "thread" then
        raise("bad argument #1 to 'resume' (coroutine expected)", 2)
    end
    return results(thread, resume(thread, ...))
end

function library.wrap(callback)
    local thread = start(callback, "wrap")
    return function(...)
        return unwrap(thread, resume(thread, ...))
    end
end
