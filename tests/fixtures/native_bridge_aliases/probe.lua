alias_records = {}
local function record(line)
    alias_records[#alias_records + 1] = line
    print(line)
end

local function probe(id, hash, ...)
    local result = table.pack(pcall(Citizen.InvokeNative, hash, ...))
    local parts = {'CHECK', id, tostring(result.n - 1)}
    for index = 2, result.n do
        local value = result[index]
        parts[#parts + 1] = type(value) .. '=' .. tostring(value)
    end
    record(table.concat(parts, '|'))
end
CreateThread(function()
    for _, pair in ipairs({
        {'area', 0xCE5D0E5E315DB238},
        {'decoration', 0x5F5D1665E352A839},
        {'tint', 0x4CFFC65454C93A49}
    }) do
        local name, hash = pair[1], pair[2]
        probe(name, hash, 0, 12, 34)
        probe(name .. '_missing', hash)
        probe(name .. '_integer', hash, 0, Citizen.ResultAsInteger())
        probe(name .. '_pointer', hash, 0, Citizen.PointerValueFloatInitialized(4.5))
    end
    probe('heading', 0xE0FF064D, 0, Citizen.PointerValueFloatInitialized(4.5))
    probe('coords', 0xDF70B41B, 0, Citizen.PointerValueFloatInitialized(4.5), 2.5, 3.5)
    probe('tint_int', 0xA23FE32C, 0, Citizen.PointerValueIntInitialized(42), 34)
    local function init(kind, label, ...)
        local ok, result = pcall(Citizen['PointerValue' .. kind .. 'Initialized'], ...)
        local id = kind .. '_' .. label
        if ok then
            probe(id, 0xCE5D0E5E315DB238, result, Citizen.ResultAsInteger())
        else
            record('CHECK|' .. id .. '|' .. result)
        end
    end
    for _, kind in ipairs({'Int', 'Float'}) do
        init(kind, 'absent')
        init(kind, 'nil', nil)
        init(kind, 'fraction', 1.25)
        init(kind, 'numeric_text', '23')
        init(kind, 'text', 'abc')
        init(kind, 'boolean', true)
        init(kind, 'table', {})
        init(kind, 'marker', Citizen.PointerValueInt())
    end
    local first = Citizen.PointerValueIntInitialized(-7)
    local second = Citizen.PointerValueFloatInitialized(1.25)
    probe('mixed', 0x804b9f7b, first, second, first)
    probe('anyway', 0x804b9f7b, first, Citizen.ReturnResultAnyway(), second)
    probe('string', 0x387246b7, -1, first, Citizen.ResultAsString(), second)
    local v = Citizen.PointerValueVector()
    probe('unknown_vector', 0xCE5D0E5E315DB238, v)
    probe('known_vector', 0x804B9F7B, v)
    probe('unknown_mixed', 0xCE5D0E5E315DB238, Citizen.PointerValueIntInitialized(-7), v, Citizen.ResultAsVector())
    probe('unknown_return_vec', 0xCE5D0E5E315DB238, Citizen.ResultAsVector())
    probe('vector_with_args', 0x4CFFC65454C93A49, 1.5, 2.5, 3.5, Citizen.ResultAsVector())
    probe('vector_repeat', 0x804B9F7B, v, v, first)
    record('CHECK|DONE')
end)
