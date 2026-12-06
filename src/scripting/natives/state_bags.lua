local ensure, get_network_id, get_value, set_value = ...
local proxy, text = setmetatable, tostring

local function state(bag)
    return proxy({}, {
        __index = function(_, key)
            if key == 'set' then
                return function(_, name, value, replicated)
                    set_value(bag, name, value, replicated)
                end
            end
            return get_value(bag, key)
        end,
        __newindex = function(_, key, value)
            set_value(bag, key, value, true)
        end
    })
end

local function entity(handle)
    return proxy({}, {
        __index = function(_, key)
            if key == 'state' then
                ensure(handle)
                return state('entity:' .. get_network_id(handle))
            end
        end
    })
end

local function player(id)
    return proxy({}, {
        __index = function(_, key)
            if key == 'state' then
                return state('player:' .. text(id))
            end
        end
    })
end

return entity, player, state('global')
