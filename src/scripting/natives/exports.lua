local resolve, add, generation = ...
local type, tostring, error, setmetatable = type, tostring, error, setmetatable
local exportsCallbackCache = {}
local lookup

local exports = setmetatable({}, {
    __index = function(t, k)
        local resource = k

        return setmetatable({}, {
            __index = function(t2, k2)
                if not k2 or type(k2) ~= 'string' then
                    error('Invalid export name: ' .. tostring(k2), 2)
                end

                local entry = lookup(resource, k2)

                if not entry then
                    error('No such export ' .. k2 .. ' in resource ' .. tostring(resource), 2)
                end

                return function(self, ...)
                    return entry.callback(self, ...)
                end










            end,

            __newindex = function(t, k, v)
                error('cannot set values on an export resource', 2)
            end
        })
    end,

    __newindex = function(t, k, v)
        error('cannot set values on exports', 2)
    end,

    __call = function(t, exportName, func)
        add(exportName, func)


    end
})

function lookup(resource, name)
    local by_name = exportsCallbackCache[resource]
    if resource == nil or resource ~= resource then
        exportsCallbackCache[resource] = nil
    end
    local owner = tostring(resource)
    local entry = by_name and by_name[name]
    if entry and entry.generation == generation(owner) then return entry end
    local callback, current_generation = resolve(owner, name)
    if not callback then
        if by_name then by_name[name] = nil end
        return nil
    end
    if not by_name then
        by_name = exportsCallbackCache[resource] or {}
        exportsCallbackCache[resource] = by_name
    end
    entry = { callback = callback, generation = current_generation }
    by_name[name] = entry
    return entry
end

return exports
