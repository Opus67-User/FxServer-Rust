local scalar_slot, get_metafield = ...
local format = string.format

return function(hash)
    local kind, raw_field, fail = type, rawget, error
    return function(value)
        if value == nil then return 0 end
        local slot = scalar_slot(value)
        if slot ~= nil then return slot end

        if kind(value) ~= "table" then
            fail(format("native %016x: invalid lua type: %s", hash, kind(value)), 0)
        end

        slot = scalar_slot(raw_field(value, "__data"))
        if slot ~= nil then return slot end

        local data = get_metafield(value)
        if data == nil then fail(format("native %016x: invalid table argument", hash), 0) end
        if kind(data) == "function" then data = data(value) end

        slot = scalar_slot(data)
        if slot == nil then fail(format("native %016x: invalid lua type in __data", hash), 0) end
        return slot
    end
end
