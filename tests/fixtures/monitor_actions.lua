local commands, events, timers, shown, traces, dropped = {}, {}, {}, {}, {}, {}
local invoking
function GetConvar(name, fallback) return name == 'txAdminServerMode' and 'true' or fallback end
function GetConvarBool(_, fallback) return fallback end
function GetInvokingResource() return invoking end
function RegisterCommand(name, fn) commands[name] = fn end
function RegisterNetEvent(name, fn) events[name] = fn end
function AddEventHandler(name, fn) events[name] = fn end
function SetTimeout(ms, fn) timers[ms] = fn end
function SetHttpHandler() end
function CreateThread() end
function CancelEvent() end
function TriggerEvent() end
function DoesPlayerExist(id) return id == 12 or id == 34 end
function GetPlayers() return {'12','34'} end
function GetPlayerIdentifiers(id) return {'test:'..id, 'other:'..id} end
function PrintStructuredTrace(text) traces[#traces+1] = json.decode(text) end
function TriggerClientEvent(...) shown[#shown+1] = table.pack(...) end
function DropPlayer(id, text) dropped[#dropped+1] = {id, text} end

function checkActions()
    local initial = {json.encode({netId=12,pendingWarn={targetNetId=12,reason='test',author='staff',actionId='stored'}})}
    local function walk(id) source = id events['txsv:startedWalking']() end
    invoking = 'resource'
    commands.txainitialdata(0,initial)
    invoking = nil
    commands.txainitialdata(12,initial)
    walk(12)
    assert(#shown==0)
    commands.txainitialdata(0,initial)
    timers[300000]()
    walk(12)
    assert(#shown==0)
    commands.txainitialdata(0,initial)
    walk(34)
    assert(#shown==0)
    walk(12)
    walk(12)
    assert(#shown==1 and shown[1][1]=='txcl:showWarning' and shown[1][2]==12)
    assert(shown[1][3]=='staff' and shown[1][4]=='test' and shown[1][5]=='stored' and shown[1][6]==false)
    source = 34
    events['txsv:ackWarning']('stored')
    assert(#traces==0)
    source = 12
    events['txsv:ackWarning']('stored')
    events['txsv:ackWarning']('stored')
    assert(#traces==1 and traces[1].actionId=='stored')
    commands.txainitialdata(0,initial)
    events.playerDropped('test','monitor',0)
    walk(12)
    assert(#shown==1)
    commands.txaevent(0,{'playerWarned',json.encode({targetNetId=12,reason='new',actionId='now'})})
    assert(#shown==2 and shown[2][6]==true)
    commands.txaevent(0,{'playerBanned',json.encode({targetIds={'other:34','test:34'},kickMessage='blocked'})})
    assert(#dropped==0)
    timers[0]()
    assert(#dropped==1 and dropped[1][1]=='34' and dropped[1][2]=='[txAdmin] blocked')
end
