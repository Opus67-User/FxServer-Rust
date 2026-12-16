local resolve, add, generation = ...
local kind, stringify, fail, set_mt = type, tostring, error, setmetatable
local cached = {}

return set_mt({}, {
    __index = function(_, resource)
        return set_mt({}, {
            __index = function(_, name)
                if kind(name) ~= "string" then
                    fail("Invalid export name: " .. stringify(name), 2)
                end
                local by_name = cached[resource]
                if resource == nil or resource ~= resource then
                    cached[resource] = nil
                end
                local owner = stringify(resource)
                local entry = by_name and by_name[name]
                if not entry or entry.generation ~= generation(owner) then
                    local callback, current_generation = resolve(owner, name)
                    if not callback then
                        if by_name then
                            by_name[name] = nil
                        end
                        fail("No such export " .. name .. " in resource " .. stringify(resource), 2)
                    end
                    entry = { callback = callback, generation = current_generation }
                    if not by_name then
                        by_name = cached[resource] or {}
                        cached[resource] = by_name
                    end
                    by_name[name] = entry
                end
                return function(self, ...)
                    return entry.callback(self, ...)
                end
            end,
            __newindex = function()
                fail("cannot set values on an export resource", 2)
            end
        })
    end,
    __newindex = function()
        fail("cannot set values on exports", 2)
    end,
    __call = function(_, name, callback)
        add(name, callback)
    end
})
