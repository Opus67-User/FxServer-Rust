local natives, markers, data_metafield, make_dispatch, fast = ...
local result_integer, result_long, result_float, result_string, return_anyway = table.unpack(markers)
local kind, number_kind, to_integer, raw_field, fail = type, math.type, math.tointeger, rawget, error
local pack_args, unpack_args = table.pack, table.unpack
local pack_bytes, unpack_bytes, format, sub = string.pack, string.unpack, string.format, string.sub

local function native_error(hash, message)
    fail(format("native %016x: %s", hash, message), 0)
end

local function scalar(value)
    local value_type = kind(value)
    return value_type == "string" or value_type == "number" or value_type == "boolean"
end

local function argument(value, hash)
    if value == nil or scalar(value) then return value end
    if kind(value) ~= "table" then
        native_error(hash, "invalid lua type: " .. kind(value))
    end

    local data = raw_field(value, "__data")
    if scalar(data) then return data end
    data = data_metafield(value)
    if data == nil then native_error(hash, "invalid table argument") end
    if kind(data) == "function" then data = data(value) end
    if not scalar(data) then native_error(hash, "invalid lua type in __data") end
    return data
end

local function float_bits(value)
    return (unpack_bytes("<I4", pack_bytes("<f", value)))
end

local function string_argument(value, hash, index)
    if kind(value) == "string" then return value end
    if value == nil or value == false then return nil end
    if kind(value) == "number" then
        local word = number_kind(value) == "integer" and value or float_bits(value)
        if word == 0 then return nil end
    end
    native_error(hash, format("arg[%d]: expected pointer, got non-zero integer", index))
end

local function convert_result(hash, result, declared_type, requested_type)
    if requested_type == result_string then
        if declared_type ~= nil and declared_type ~= "string" then
            native_error(hash, "result type is not a string")
        end
        return result
    end

    local word = result or 0
    if declared_type == "string" then
        word = result ~= nil and 0xdeadbeef7fedcafe or 0
    elseif declared_type == "float" then
        word = float_bits(result)
    elseif declared_type == "int32" or declared_type == "float_bits" then
        word = word & 0xffffffff
    elseif declared_type == "void" and word ~= 0 then
        word = 0xdeadbeef7fedcafe
    end
    if requested_type == result_long then return word end

    local low = word & 0xffffffff
    if requested_type == result_float then
        return (unpack_bytes("<f", pack_bytes("<I4", low)))
    end
    if low == 0 and requested_type ~= result_integer then return false end
    if low >= 0x80000000 then return low - 0x100000000 end
    return low
end

local function invoke_general(hash, ...)
    hash = to_integer(hash) or 0
    local entry = natives[hash]
    local raw = pack_args(...)
    local args, count = {}, 0
    local requested_type
    for index = 1, raw.n do
        local value = raw[index]
        if value == result_integer or value == result_long or value == result_float or value == result_string then
            requested_type = value
        elseif value ~= return_anyway then
            count = count + 1
            if count > 32 then native_error(hash, "too many arguments") end
            args[count] = argument(value, hash)
        end
    end

    if entry == nil then return convert_result(hash, nil, nil, requested_type) end
    local handler, argument_types, result_type = unpack_args(entry)
    for index = 1, #argument_types do
        if sub(argument_types, index, index) == "s" then
            args[index] = string_argument(args[index], hash, index - 1)
        end
    end
    local result = handler(unpack_args(args, 1, #argument_types))
    return convert_result(hash, result, result_type, requested_type)
end

return {
    InvokeNative = make_dispatch(invoke_general, fast, result_integer, result_float, result_string),
    ResultAsInteger = function() return result_integer end,
    ResultAsLong = function() return result_long end,
    ResultAsFloat = function() return result_float end,
    ResultAsString = function() return result_string end,
    ReturnResultAnyway = function() return return_anyway end,
}
