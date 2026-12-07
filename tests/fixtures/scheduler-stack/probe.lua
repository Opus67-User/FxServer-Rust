local function capture(label)
    local trace = FormatStackTrace()
    local escaped = type(trace) == 'string' and trace:gsub('\n', '\\n') or tostring(trace)
    print(('SCHEDULER-STACK|%s|%s|%s'):format(label, type(trace), escaped))
end

AddEventHandler('scheduler-stack:probe', function()
    capture('event')
    Wait(0)
    capture('event-resumed')
end)

CreateThread(function()
    capture('thread')
    Wait(0)
    capture('thread-resumed')
    TriggerEvent('scheduler-stack:probe')
end)

SetTimeout(50, function()
    capture('timeout')
    exports['scheduler-stack-provider']:capture(capture)
end)
