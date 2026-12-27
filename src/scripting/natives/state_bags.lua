local EnsureEntityStateBag, get_network_id, get_entity, get_value, set_value, extend = ...
local type, tostring, tonumber, error, setmetatable = type, tostring, tonumber, error, setmetatable
local EXT_ENTITY, EXT_PLAYER = 41, 42

local function NewStateBag(es)
    return setmetatable({}, {


        __index = function(_, s)
            if s == 'set' then
                return function(_, s2, v2, r2)
                    set_value(es, s2, v2, r2)
                end
            end

            return get_value(es, s)

        end,

        __newindex = function(_, s, v)
            set_value(es, s, v, true)

        end
    })
end

local function GetEntityStateBagId(entityGuid)
    return ('entity:%d'):format(get_network_id(entityGuid))
end

local entityMT
entityMT = {







    __index = function(t, s)
        if s == 'state' then
            local es = GetEntityStateBagId(t.__data)

            EnsureEntityStateBag(t.__data)

            return NewStateBag(es)
        end

        return nil


    end,

    __newindex = function()
        error('Setting values on Entity is not supported at this time.', 2)
    end,

    __ext = EXT_ENTITY,

    __pack = function(self, t)
        return tostring(get_network_id(self.__data))
    end,

    __unpack = function(data, t)
        local ref = get_entity(tonumber(data))

        return setmetatable({
            __data = ref
        }, entityMT)
    end
}

local playerMT
playerMT = {


    __index = function(t, s)
        if s == 'state' then
            local pid = t.__data
            local es = ('player:%d'):format(pid)

            return NewStateBag(es)
        end

        return nil





    end,

    __newindex = function()
        error('Setting values on Player is not supported at this time.', 2)
    end,

    __ext = EXT_PLAYER,

    __pack = function(self, t)
        return tostring(self.__data)
    end,

    __unpack = function(data, t)
        local ref = tonumber(data)

        return setmetatable({
            __data = ref
        }, playerMT)
    end
}

extend(entityMT); extend(playerMT)

function Entity(ent)
    if type(ent) == 'number' then
        return setmetatable({
            __data = ent
        }, entityMT)
    end

    return ent
end

function Player(ent)
    if type(ent) == 'number' or type(ent) == 'string' then
        return setmetatable({
            __data = tonumber(ent)
        }, playerMT)
    end

    return ent
end

GlobalState = NewStateBag('global')
