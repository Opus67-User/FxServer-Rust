local doStackFormat = ...
local table_unpack, Citizen, cb = table.unpack, Citizen, {}

return function(ref, arguments, count)
    local argsSerialized = ''
    local function msgpack_unpack() return arguments, 1, count end

    local err
    local retvals = false

    return

    function()
        local status, result = xpcall(function()
            retvals = { ref(table_unpack(msgpack_unpack(argsSerialized))) }
        end, doStackFormat)

        if not status then
            err = result or ''
        end

        return err or retvals, cb, Citizen




    end
end
