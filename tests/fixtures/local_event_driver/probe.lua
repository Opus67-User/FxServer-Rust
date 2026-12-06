local function value(id, ...)
    local values = table.pack(...)
    local output = {}
    for index = 1, values.n do
        local entry = values[index]
        output[index] = (math.type(entry) or type(entry)) .. ':' .. tostring(entry)
    end
    print(('local-event %s %d %s'):format(id, values.n, table.concat(output, '|')))
end

value('cancel-outside', WasEventCanceled(), CancelEvent(), WasEventCanceled())
value('registered', RegisterResourceAsEventHandler('local:none'))
value('registered-hash', Citizen.InvokeNative(0xd233a168, 'local:none'))

source = 'driver-source'
AddEventHandler('local:shared', function(_, _, _, data)
    value('driver-arguments', source, data.key)
end)
local payload = {[1] = 'array-part', key = 'original'}
value('shared-result', TriggerEvent('local:shared', 42, 0.125, 'a\0b', payload, nil, false))
value('shared-after', source, payload.key, WasEventCanceled(),
    Citizen.InvokeNative(0x58382a19, Citizen.ResultAsInteger()))
value('cancel-after', CancelEvent(), WasEventCanceled())

AddEventHandler('local:inner', function()
    value('inner-cancel', source, Citizen.InvokeNative(0xfa29d35d))
end)
AddEventHandler('local:outer', function()
    value('nested-trigger', TriggerEvent('local:inner'), WasEventCanceled(), source)
end)
value('outer-result', TriggerEvent('local:outer'), WasEventCanceled(), source)

AddEventHandler('local:remove', function() error('expected local event fixture error') end)
local removed = AddEventHandler('local:remove', function() value('removed-handler-fired') end)
AddEventHandler('local:remove', function() value('later-handler', source) end)
value('remove-handle', type(removed.name), math.type(removed.key), RemoveEventHandler(removed))
value('removed-trigger', TriggerEvent('local:remove'), source)

local raw = string.char(0x94, 0x11, 0xc3, 0xc0, 0xa2, 0x6f, 0x6b)
value('native-payload', TriggerEventInternal('local:raw', raw, #raw))
value('hash-payload', Citizen.InvokeNative(0x91310870, 'local:raw', raw, #raw,
    Citizen.ResultAsLong()))
local scalar = string.char(0x42)
value('scalar-payload', TriggerEventInternal('local:raw', scalar, #scalar))
value('missing', TriggerEvent('local:missing'), WasEventCanceled())
value('source-result', TriggerEvent('local:source'), source)

AddEventHandler('local:array', function(...)
    local integer, whole, entries, _, last = ...
    value('array-arguments', select('#', ...), integer, whole, #entries, entries[1], entries[2], last)
end)
value('array-result', TriggerEvent('local:array', -4294967297, 1.0, {false, 'value'}, nil, 'end', nil))

AddEventHandler('local:wildcard', setmetatable({}, {__call = function()
    value('wildcard-callback', source)
end}))
RegisterResourceAsEventHandler('local:wildcard')
RegisterResourceAsEventHandler('*')
value('wildcard-result', TriggerEvent('local:wildcard'))

AddEventHandler('__cfx_nui:fixture', function() value('reserved-handler-fired') end)
value('reserved-result', TriggerEvent('__cfx_nui:fixture'), WasEventCanceled())
value('complete')
