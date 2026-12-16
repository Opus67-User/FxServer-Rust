local owner = GetCurrentResourceName()
assert(owner == 'ped_a' or owner == 'ped_b')
local phase = 'registration'
local calls = 0

local function describe(value)
    if type(value) == 'string' then
        local hex = value:gsub('.', function(byte) return ('%02x'):format(byte:byte()) end)
        return 'string:' .. #value .. ':' .. hex
    end
    if type(value) == 'table' then
        return next(value) == nil and 'empty-table' or 'table'
    end
    return type(value) .. ':' .. tostring(value)
end

local function register(label)
    print(('REGISTER|%s|%s'):format(owner, label))
    return Citizen.ResultAsObject2(function(bytes)
        calls = calls + 1
        print(('DECODE|%s|%s|%s|%d|%s'):format(owner, phase, label, calls, describe(bytes)))
        if owner == 'ped_b' then error(label, 0) end
        return label, 'extra'
    end)
end

local first = register('first')
local second = register('second')

local function observe(label, fn, ...)
    phase = label
    local results = table.pack(pcall(fn, ...))
    local fields = { 'RESULT', owner, phase, tostring(results[1]), tostring(results.n - 1), tostring(calls) }
    for i = 2, results.n do
        fields[#fields + 1] = describe(results[i])
    end
    print(table.concat(fields, '|'))
end

RegisterCommand(owner, function()
    observe('second', Citizen.InvokeNative, 0xB8584FEF, second)
    observe('first', Citizen.InvokeNative, 0xB8584FEF, first)
    observe('named', GetAllPeds)
    observe('default', function()
        return Citizen.InvokeNative(0xB8584FEF, Citizen.ResultAsObject2())
    end)
    phase = 'idle'
end, false)
print('READY|' .. owner)
