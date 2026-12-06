local resolve, add = ...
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
                if not by_name then
                    by_name = {}
                    cached[resource] = by_name
                end
                local callback = by_name[name]
                if not callback then
                    callback = resolve(stringify(resource), name)
                    if not callback then
                        fail("No such export " .. name .. " in resource " .. stringify(resource), 2)
                    end
                    by_name[name] = callback
                end
                return function(self, ...)
                    return callback(self, ...)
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
