records = {}
local resource = GetCurrentResourceName()

local function record(label, ...)
    local values = table.pack(...)
    for i = 1, values.n do values[i] = tostring(values[i]) end
    records[#records + 1] = 'CHECK|' .. label .. '|' .. table.concat(values, ' ')
    print(records[#records])
end

local function check(moment)
    local group, object = 'group.' .. moment, 'probe.' .. moment
    ExecuteCommand(('add_ace %s %s allow'):format(group, object))
    ExecuteCommand(('add_principal resource.%s %s'):format(moment, group))
    ExecuteCommand(('set rights_%s 1'):format(moment))
    record(moment,
        IsPrincipalAceAllowed(group, object),
        IsPrincipalAceAllowed('resource.' .. moment, object),
        GetConvar('rights_' .. moment, 'none'),
        IsAceAllowed('command'),
        IsAceAllowed('command.add_ace'),
        IsPrincipalAceAllowed('resource.' .. resource, 'command.add_ace'))
end

ExecuteCommand('add_unsafe_worker_permission ' .. resource)
ExecuteCommand('add_unsafe_csharp_permission ' .. resource)
check('load')
CreateThread(function()
    check('thread')
    Wait(0)
    check('wait')
end)
SetTimeout(0, function() check('timeout') end)
AddEventHandler('onResourceStart', function(name)
    if name == resource then check('resource_start') end
end)
AddEventHandler('onServerResourceStart', function(name)
    if name == resource then check('server_resource_start') end
end)
AddEventHandler('rights:check', check)
AddEventHandler('rights:done', function() record('done') end)
