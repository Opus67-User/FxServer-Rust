source = 'sender'

AddEventHandler('yielding-local-event:complete', function()
    assert(source == '')
    print('yielding-local-event complete')
end)

TriggerEvent('yielding-local-event:fail')
assert(TriggerEvent('yielding-local-event:run', 'a\0b', {flag = true}, nil, false) == false)
assert(WasEventCanceled() == 1 and source == 'sender')
TriggerEvent('yielding-local-event:unhandled')
assert(not WasEventCanceled())
print('yielding-local-event trigger-returned')
