local scalar_slot, get_metafield = ...
local format = string.format
local kind, raw_field, fail = type, rawget, error

local function table_argument(value, hash)
    if kind(value) ~= "table" then
        fail(format("native %016x: invalid lua type: %s", hash, kind(value)), 0)
    end

    local slot = scalar_slot(raw_field(value, "__data"))
    if slot ~= nil then return slot end

    local data = get_metafield(value)
    if data == nil then fail(format("native %016x: invalid table argument", hash), 0) end
    if kind(data) == "function" then data = data(value) end

    slot = scalar_slot(data)
    if slot == nil then fail(format("native %016x: invalid lua type in __data", hash), 0) end
    return slot
end

return function(hash)
    if hash == nil then return table_argument end
    return function(value)
        if value == nil then return 0 end
        local slot = scalar_slot(value)
        if slot ~= nil then return slot end
        return table_argument(value, hash)
    end
end
