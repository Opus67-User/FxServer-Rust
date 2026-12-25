local ensure, get_network_id, get_entity, get_value, set_value, extend = ...
local proxy, text, number, kind, error = setmetatable, tostring, tonumber, type, error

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

local entity_type = {
    __ext = 41,
    __index = function(self, key)
        if key == 'state' then
            local id = get_network_id(self.__data)
            ensure(self.__data)
            return state(('entity:%d'):format(id))
        end
    end,
    __newindex = function()
        error('Setting values on Entity is not supported at this time.', 2)
    end,
    __pack = function(self)
        return text(get_network_id(self.__data))
    end
}

function entity_type.__unpack(data)
    return proxy({__data = get_entity(number(data))}, entity_type)
end

local player_type = {
    __ext = 42,
    __index = function(self, key)
        if key == 'state' then
            return state(('player:%d'):format(self.__data))
        end
    end,
    __newindex = function()
        error('Setting values on Player is not supported at this time.', 2)
    end,
    __pack = function(self)
        return text(self.__data)
    end
}

function player_type.__unpack(data)
    return proxy({__data = number(data)}, player_type)
end

extend(entity_type)
extend(player_type)

local function entity(handle)
    if kind(handle) == 'number' then
        return proxy({__data = handle}, entity_type)
    end
    return handle
end

local function player(id)
    if kind(id) == 'number' or kind(id) == 'string' then
        return proxy({__data = number(id)}, player_type)
    end
    return id
end

return entity, player, state('global')
