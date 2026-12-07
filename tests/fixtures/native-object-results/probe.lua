local own = GetCurrentResourceName()
RegisterCommand('object_result_probe', function() end, true)

local function display(value)
    if type(value) ~= 'table' then return type(value) .. ':' .. tostring(value) end
    return 'table:' .. tostring(#value)
end

local function emit(label, result)
    print(('OBJECT-PROBE|%s|%s'):format(label, display(result)))
end

local raw = Citizen.InvokeNative
local as_object = Citizen.ResultAsObject2(function() return 'unexpected-decoder' end)
local as_vector = Citizen.ResultAsVector()

for _, entry in ipairs(raw(0xD4BEF069, as_object)) do
    if entry.name == 'object_result_probe' then
        print(('OBJECT-PROBE|commands|%s|%d'):format(entry.resource, entry.arity))
    end
end
local owned = raw(0x97628584, own, as_object)
print(('OBJECT-PROBE|owned|%s|%s'):format(display(owned), owned[1].name))
emit('missing-resource', raw(0x97628584, 'never_registered_object_probe', as_object))

GlobalState.object_probe = { text = 'a\0b', n = 7, ok = true }
local bag = raw(0x637F4C75, 'global', 'object_probe', as_object)
print(('OBJECT-PROBE|bag|%s|%d|%d'):format(tostring(bag.ok), bag.n, #bag.text))
local keys = raw(0x78D864C7, 'global', as_object)
local found = false
for _, key in ipairs(keys) do found = found or key == 'object_probe' end
print('OBJECT-PROBE|bag-keys|' .. tostring(found))
emit('bag-missing', raw(0x637F4C75, 'global', 'never_set', as_object))
emit('all-peds', raw(0xB8584FEF, as_object))
emit('all-vehicles', raw(0x332169F5, as_object))
emit('pool', raw(0x2B9D4F50, 'CVehicle', as_object))
emit('implicit', raw(0x332169F5))
emit('legacy-marker', raw(0x332169F5, Citizen.ResultAsObject()))

local function mismatch(label, hash, marker)
    local ok, error = pcall(raw, hash, marker)
    print(('OBJECT-PROBE|%s|%s|%s'):format(label, tostring(ok),
        ok and tostring(error) or tostring(error):match('result type is not .*')))
end

mismatch('integer-as-object', 0x804B9F7B, as_object)
mismatch('integer-as-vector', 0x804B9F7B, as_vector)
mismatch('object-as-string', 0x332169F5, Citizen.ResultAsString())
print('OBJECT-PROBE|done')
