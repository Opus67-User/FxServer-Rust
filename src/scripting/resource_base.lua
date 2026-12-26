local charge_source, check_budget, source_limit, traceback, error_value, wrappers = ...
charge_source = charge_source or function() end
check_budget = check_budget or function() end
local base_load, protected, extended = load, pcall, xpcall
local type, tostring, find, raise = type, tostring, string.find, error
local byte, substring = string.byte, string.sub
setmetatable(wrappers, {__mode = "k"})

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
        return (handler(error_value(message)))
    end
    wrappers[on_error] = "handler"
    return checked(extended(fn, on_error, ...))
end

wrappers[pcall], wrappers[xpcall] = "hidden", "hidden"
wrappers[protected], wrappers[extended] = "pcall", "xpcall"
wrappers[traceback] = "debug.traceback"
wrappers["pcall"], wrappers["xpcall"], wrappers["debug.traceback"] = pcall, xpcall, traceback
debug = {traceback = traceback}

local function binary(source)
    return type(source) == "string" and byte(source) == 27
end

local function chunk_name(name)
    if type(name) ~= "string" then return tostring(name) end
    local first = byte(name)
    if first == 27 then return "binary string" end
    if first == 61 or first == 64 then return substring(name, 2) end
    return name
end

function load(source, name, mode, ...)
    if mode ~= nil then
        if type(mode) == "number" then mode = tostring(mode) end
        if type(mode) ~= "string" then raise("load mode must be a string", 2) end
        local text_at = find(mode, "t", 1, true)
        local zero_at = find(mode, "\0", 1, true)
        if not binary(source) and (not text_at or (zero_at and zero_at < text_at)) then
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
                raise("reader function must return a string", 5)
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
    if binary(source) and (mode == nil or find(mode, "b", 1, true)) then
        return nil, chunk_name(name or source) .. ": bad binary format (forbidden)"
    end
    return base_load(source, name, "t", ...)
end
