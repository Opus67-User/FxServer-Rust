local slots, markers, data_metafield, make_dispatch, fast, make_pointer, vector_components, entries, bad_pointer_argument = ...
local result_integer, result_long, result_float, result_string, result_vector, result_object, return_anyway =
    table.unpack(markers)
local kind, number_kind, to_integer, raw_field, fail = type, math.type, math.tointeger, rawget, error
local pack_args, unpack_args = table.pack, table.unpack
local pack_bytes, unpack_bytes, format, sub = string.pack, string.unpack, string.format, string.sub
local pointers = setmetatable({}, {__mode = "k"})
local zero_float_pointer = make_pointer()
local zero_int_pointer = make_pointer()
pointers[zero_float_pointer] = 0.0
pointers[zero_int_pointer] = 0
local zero_vector_pointer = make_pointer()
local make_vector = vector3
local zero_vector = make_vector(0, 0, 0)
pointers[zero_vector_pointer] = zero_vector
local to_number, iterate, select_args = tonumber, ipairs, select

local function native_error(hash, message)
    fail(format("native %016x: %s", hash, message), 0)
end

local function vector_type(value_type)
    return value_type == "vector2" or value_type == "vector3" or value_type == "vector4" or value_type == "quat"
end

local function data_value(value)
    local value_type = kind(value)
    return value_type == "string" or value_type == "number" or value_type == "boolean" or vector_type(value_type)
end

local function table_argument(value, hash)
    local data = raw_field(value, "__data")
    if data_value(data) then return data end
    data = data_metafield(value)
    if data == nil then native_error(hash, "invalid table argument") end
    if kind(data) == "function" then data = data(value) end
    if not data_value(data) then native_error(hash, "invalid lua type in __data") end
    return data
end

local function float_bits(value)
    return (unpack_bytes("<I4", pack_bytes("<f", value)))
end

local function pointer_output(initial, value)
    if value == nil then return initial end
    local requested = number_kind(initial)
    if requested == number_kind(value) then return value end
    if requested == "integer" then
        return (unpack_bytes("<i4", pack_bytes("<f", value)))
    end
    if number_kind(value) == "integer" then
        value = unpack_bytes("<f", pack_bytes("<i4", value))
    end
    if requested == nil then return make_vector(value, 0, 0) end
    return value
end

local function scalar_word(value)
    if value == nil or value == false then return 0 end
    if value == true then return 1 end
    if kind(value) == "string" then return 0x7fedcafe end
    if number_kind(value) == "integer" then return value & 0xffffffff end
    return float_bits(value)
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
    if requested_type == result_object then
        if declared_type == nil then
            native_error(hash, "undocumented natives cannot return an object")
        end
        if declared_type ~= "object" then native_error(hash, "result type is not an object") end
        return result
    end
    if requested_type == result_vector then
        if declared_type == nil then return zero_vector end
        if declared_type ~= "vector" then native_error(hash, "result type is not a vector") end
        return result
    end
    if requested_type == result_string then
        if declared_type ~= nil and declared_type ~= "string" then
            native_error(hash, "result type is not a string")
        end
        return result
    end

    local word = result or 0
    if declared_type == "string" or declared_type == "object" then
        word = result ~= nil and 0xdeadbeef7fedcafe or 0
    elseif declared_type == "vector" then
        word = float_bits(result.x) ~= 0 and 0xdeadbeef7fedcafe or 0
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

local function return_outputs(hash, result, result_type, requested_type, return_result, outputs)
    if not outputs then return convert_result(hash, result, result_type, requested_type) end
    local output_count = #outputs
    for index = 1, output_count do
        outputs[index] = outputs[index][2]
    end
    if return_result or requested_type ~= nil then
        return convert_result(hash, result, result_type, requested_type), unpack_args(outputs, 1, output_count)
    end
    return unpack_args(outputs, 1, output_count)
end

local function bad_number(reason)
    bad_pointer_argument(reason)
end

local function pointer_number(...)
    local value = ...
    local value_type = kind(value)
    if select_args("#", ...) == 0 then
        value_type = "no value"
    elseif value == nil or value_type == "userdata" then
        return 0
    elseif to_number(value) ~= nil then
        return value
    elseif vector_type(value_type) then
        value_type = "vector"
    end
    bad_pointer_argument("number expected, got " .. value_type)
end

local function invoke_general(hash, ...)
    hash = to_integer(hash) or 0
    local slot = slots[hash]
    local raw = {...}
    local args, count = {}, 0
    local requested_type, return_result
    local outputs
    for index = 1, select_args("#", ...) do
        local value = raw[index]
        if value == result_integer or value == result_long or value == result_float or
            value == result_string or value == result_vector or value == result_object then
            requested_type = value
        elseif value == return_anyway then
            return_result = true
        else
            count = count + 1
            if count > 32 then native_error(hash, "too many arguments") end
            local pointer = pointers[value]
            if pointer ~= nil then
                outputs = outputs or {}
                outputs[#outputs + 1] = {count, pointer}
            else
                local value_type = kind(value)
                if value_type == "table" then
                    value = table_argument(value, hash)
                    value_type = kind(value)
                end
                if value == nil or value_type == "number" or value_type == "string" or value_type == "boolean" then
                    args[count] = value
                elseif vector_type(value_type) then
                    local components = pack_args(vector_components(value))
                    if count + components.n - 1 > 32 then
                        native_error(hash, "too many arguments")
                    end
                    for component = 1, components.n do
                        args[count + component - 1] = components[component]
                    end
                    count = count + components.n - 1
                else
                    native_error(hash, "invalid lua type: " .. value_type)
                end
            end
        end
    end

    if slot == nil then
        return return_outputs(hash, nil, nil, requested_type, return_result, outputs)
    end
    local handler = entries[slot & 0xffffffff]
    local signature = slot >> 32
    local argument_types, result_type = entries[signature], entries[signature + 1]
    if outputs then
        for _, output in iterate(outputs) do
            local slot = output[1]
            local expected = sub(argument_types, slot, slot)
            if expected == "p" or expected == "P" then args[slot] = output end
        end
    end
    local pointer_count = 0
    for index = 1, #argument_types do
        local expected = sub(argument_types, index, index)
        if expected == "s" then
            args[index] = string_argument(args[index], hash, index - 1)
        elseif expected == "i" then
            args[index] = scalar_word(args[index])
        elseif expected == "f" then
            args[index] = unpack_bytes("<f", pack_bytes("<I4", scalar_word(args[index])))
        elseif expected == "p" then
            if args[index] == nil or kind(args[index]) ~= "table" then
                native_error(hash, format("arg[%d]: expected pointer", index - 1))
            end
            pointer_count = pointer_count + 1
        elseif expected == "P" and args[index] ~= nil then
            if kind(args[index]) == "table" then
                pointer_count = pointer_count + 1
            elseif args[index] == false or args[index] == 0 then
                args[index] = nil
            else
                native_error(hash, format("arg[%d]: expected pointer, got non-zero integer", index - 1))
            end
        end
    end
    if not outputs then
        return convert_result(hash, handler(unpack_args(args, 1, #argument_types)), result_type, requested_type)
    end

    local result
    if pointer_count == 0 then
        result = handler(unpack_args(args, 1, #argument_types))
    else
        local values = pack_args(handler(args[1]))
        result = values[1]
        if pointer_count == #argument_types - 1 then
            for index = 2, #argument_types do
                args[index][2] = pointer_output(args[index][2], values[index])
            end
        end
    end
    return return_outputs(hash, result, result_type, requested_type, return_result, outputs)
end

return {
    InvokeNative = make_dispatch(invoke_general, fast, result_integer, result_float, result_string, slots, entries, return_anyway, result_object, result_vector, result_long),
    ResultAsInteger = function() return result_integer end,
    ResultAsLong = function() return result_long end,
    ResultAsFloat = function() return result_float end,
    ResultAsString = function() return result_string end,
    ResultAsVector = function() return result_vector end,
    ResultAsObject = function() end,
    ResultAsObject2 = function() return result_object end,
    ReturnResultAnyway = function() return return_anyway end,
    PointerValueInt = function() return zero_int_pointer end,
    PointerValueIntInitialized = function(...)
        local word = to_integer((pointer_number(...)))
        if word == nil then bad_number("number has no integer representation") end
        local pointer = make_pointer()
        word = word & 0xffffffff
        pointers[pointer] = word >= 0x80000000 and word - 0x100000000 or word
        return pointer
    end,
    PointerValueFloat = function() return zero_float_pointer end,
    PointerValueVector = function() return zero_vector_pointer end,
    PointerValueFloatInitialized = function(...)
        pointer_number(...)
        local pointer = make_pointer()
        pointers[pointer] = 0.0
        return pointer
    end,
}
