source = 'receiver'

AddEventHandler('yielding-local-event:fail', function()
    Wait(0)
    error('expected resumed event fixture error')
end)

AddEventHandler('yielding-local-event:run', function(raw, object, hole, last)
    assert(source == '')
    assert(raw == 'a\0b' and object.flag and hole == nil and last == false)
    print('yielding-local-event before')
    CancelEvent()
    Wait(0)
    assert(source == 'receiver')
    assert(raw == 'a\0b' and object.flag and last == false)
    CancelEvent()
    print('yielding-local-event after')
    TriggerEvent('yielding-local-event:complete')
end)
