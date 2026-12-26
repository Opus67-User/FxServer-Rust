local function check(name, ...)
    print('CHECK|lua|' .. name .. '|' .. json.encode({...}))
end

exports('Add', function(left, right) return left + right, 'second' end)
exports('Later', function(value) Wait(50) return value * 2 end)
exports('Call', function(callback) return callback('from lua') end)

AddEventHandler('csharp:ready', function(values, callback)
    check("ready", values, GetInvokingResource() or "none")
    check('callback', callback(4, 'x'))
end)

AddEventHandler('csharp:cancel', function() CancelEvent() end)

CreateThread(function()
    Wait(1500)
    local peer = exports.csharp_a
    check('export', peer:Sum(2, 3))
    if GetConvarInt('csharp_threads', 0) ~= 0 then check('slow', peer:Slow(5)) end
    local described = peer:Describe({name = 'x', list = {1, 2, 3}})
    check('objects', described.name, described.count, described.last)
    check('throws', (pcall(function() return peer:Fail() end)))
    check('missing', pcall(function() return peer:Nothing() end))
    TriggerEvent('csharp:lua', 1, 2.5, 'text', true, nil, vector3(1, 2, 3), {a = 1}, function(value) return value + 1 end)
    ExecuteCommand('csharp_command one "two three"')
    GlobalState.fromLua = {1, 2}
    Wait(200)
    check('state', GlobalState.fromCsharp.a, GlobalState.fromCsharp.b)
    check('done')
end)
