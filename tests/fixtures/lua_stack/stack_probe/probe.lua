records = {}

local function check(label, text)
    local line = 'CHECK|' .. label .. '|' .. tostring(text):gsub('%^%d', ''):gsub('[\r\n\t]', '~')
    records[#records + 1] = line
    print(line)
end

local function describe(info)
    if not info then return 'nil' end
    return table.concat({
        info.source, info.short_src, info.what, info.currentline, info.linedefined, info.lastlinedefined,
        tostring(info.name), info.namewhat, info.nparams, tostring(info.isvararg), tostring(info.istailcall), type(info.func)
    }, ' ')
end

local function frames(label, thread)
    for level = 0, 20 do
        local info
        if thread then info = debug.getinfo(thread, level) else info = debug.getinfo(level) end
        check(label .. '.' .. level, describe(info))
        if not info then break end
    end
end

local function stack(label)
    frames(label)
    check(label .. '.traceback', debug.traceback(label))
    check(label .. '.format', Citizen.InvokeNative(0xd70c3bca, nil, 0, Citizen.ResultAsString()))
end

for _, name in ipairs({
    'AddEventHandler', 'RemoveEventHandler', 'RegisterNetEvent', 'RegisterServerEvent', 'TriggerEvent', 'TriggerClientEvent',
    'TriggerLatentClientEvent', 'GetPlayers', 'GetPlayerIdentifiers', 'GetPlayerTokens', 'PerformHttpRequest',
    'PerformHttpRequestAwait', 'RconLog', 'Entity', 'Player', 'GetPlayerEP', 'GetPlayerName', 'GetPlayerPing', 'RegisterCommand',
    'GetEntityCoords', 'ApplyPedOverlay', 'Wait', 'CreateThread', 'SetTimeout', 'print', 'pcall', 'load'
}) do
    check('function.' .. name, describe(debug.getinfo(_G[name])))
end
check('function.Await', describe(debug.getinfo(Citizen.Await)))
check('function.GetFunctionReference', describe(debug.getinfo(Citizen.GetFunctionReference)))
for _, name in ipairs({'new', 'all', 'map', 'first'}) do
    check('promise.' .. name, describe(debug.getinfo(promise[name])))
end
for name, object in pairs({exports = exports, resource = exports.stack_peer, state = GlobalState, entity = Entity(1), player = Player(1)}) do
    for _, method in ipairs({'__index', '__newindex'}) do
        check(name .. '.' .. method, describe(debug.getinfo(getmetatable(object)[method])))
    end
end
check('upvalue', debug.getupvalue(AddEventHandler, 1))

stack('main')
check('main.arguments', select('#', ...) .. type((...)))

function manifestExport() stack('manifest') end

CreateThread(function(...)
    check('thread.arguments', select('#', ...) .. type((...)))
    stack('thread')
    Wait(0)
    stack('resumed')
    Citizen.CreateThreadNow(function() stack('immediate') end)
    AddEventHandler('stack:local', function() stack('event') end)
    TriggerEvent('stack:local')
    TriggerEvent('stack_peer:call', function() stack('callback') end)
    exports.stack_peer:call(function() stack('export') end)
    exports.stack_peer:wait(function() stack('waited') end)
    exports.stack_probe:manifestExport()
    local done = promise.new()
    SetTimeout(1, function() stack('timer') done:resolve(1) end)
    Citizen.Await(done)
    stack('awaited')
    local sleeper
    CreateThread(function() sleeper = coroutine.running() Wait(1000) end)
    while not sleeper do Wait(0) end
    frames('sleeper', sleeper)
    check('sleeper.traceback', debug.traceback(sleeper))
    local callback = msgpack.unpack(msgpack.pack(print))
    for label, action in pairs({
        unknown = function() exports.stack_peer:none() end,
        assign = function() exports.stack_peer.x = 1 end,
        fail = function() exports.stack_peer:fail() end,
        index = function() return callback.x end,
        newindex = function() callback.x = 1 end,
        await = function() Citizen.Await(nil) end,
        add = function() AddEventHandler() end,
        net = function() RegisterNetEvent() end,
        ping = function() GetPlayerPing() end,
        trigger = function() TriggerEvent() end
    }) do
        check('error.' .. label, select(2, pcall(action)))
    end
    local thenable = {state = 0}
    function thenable:next(finish)
        SetTimeout(1, function() self.state, self.value = 3, 'custom' finish() end)
    end
    check('thenable', Citizen.Await(thenable))
    check('DONE', #records)
end)
