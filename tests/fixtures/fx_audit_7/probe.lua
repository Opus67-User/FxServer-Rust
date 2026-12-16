local id = GetCurrentResourceName()
assert(id == 'ped_a' or id == 'ped_b')
assert(_G.ped_owner == nil)
_G.ped_owner = id

local calls = 0
local function decode(bytes)
    calls = calls + 1
    assert(type(bytes) == 'string' and bytes == string.char(0x90))
    if id == 'ped_b' then error('ped_b decoder', 0) end
    return id, 'extra'
end

local marker = Citizen.ResultAsObject2(decode)
assert(calls == 0)
local ok, result, extra = pcall(decode, string.char(0x90))
if id == 'ped_a' then
    assert(ok and result == id and extra == 'extra')
else
    assert(not ok and result == 'ped_b decoder')
end
assert(calls == 1)
calls = 0

RegisterCommand(id, function(_, args)
    assert(_G.ped_owner == id)
    local function check(label, ...)
        local value = ...
        assert(select('#', ...) == 1, label)
        assert(type(value) == 'table' and next(value) == nil, label)
        assert(calls == 0, label)
        print(('PED|%s|%s|%s'):format(id, args[1], label))
    end
    check('custom', Citizen.InvokeNative(0xB8584FEF, marker))
    check('named', GetAllPeds())
    check('default', Citizen.InvokeNative(0xB8584FEF, Citizen.ResultAsObject2()))
end, false)
print('READY|' .. id)
