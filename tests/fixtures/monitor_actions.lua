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
local cancelled = false
function CancelEvent() cancelled = true end
function TriggerEvent() end
function DoesPlayerExist(id) return id == 12 or id == 34 end
function GetPlayers() return {'12','34'} end
function GetPlayerIdentifiers(id) return {'test:'..id, 'other:'..id} end
function GetPlayerName(id) return 'Player '..id end
function GetPlayerTokens(id) return id == 12 and {'one', 'two'} or {} end
function PrintStructuredTrace(text) traces[#traces+1] = json.decode(text) end
function TriggerClientEvent(...) shown[#shown+1] = table.pack(...) end
function DropPlayer(id, text) dropped[#dropped+1] = {id, text} end

function checkActions()
    source = 12
    events.playerJoining()
    assert(table.concat(traces[1].player.hwids, ',') == 'one,two')
    source = 34
    events.playerJoining()
    assert(#traces[2].player.hwids == 0)
    traces = {}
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
    local kick = {'playerKicked',json.encode({target=12,reason='test',dropMessage='removed'})}
    commands.txaevent(0,kick)
    events.playerDropped('left','monitor',0)
    timers[0]()
    assert(#dropped==1)
    commands.txaevent(0,kick)
    timers[0]()
    assert(#dropped==2 and dropped[2][1]==12 and dropped[2][2]=='[txAdmin] removed')
    local restart = {'scheduledRestart',json.encode({translatedMessage='Restart in 1 minute'})}
    local shutdown = {'serverShuttingDown',json.encode({message='Restarting'})}
    commands.txaevent(12,shutdown)
    invoking = 'resource'
    commands.txaevent(0,shutdown)
    invoking = nil
    commands.txaevent(0,restart)
    assert(#shown==3 and shown[3][1]=='txcl:showAnnouncement' and shown[3][2]==-1)
    assert(shown[3][3]=='Restart in 1 minute' and shown[3][4]=='txAdmin')
    cancelled = false
    local refusal
    local function reason(message) refusal = message end
    events.playerConnecting('test',reason)
    assert(not cancelled and not refusal and #dropped==2)
    commands.txaevent(0,shutdown)
    assert(#dropped==4 and dropped[3][1]=='12' and dropped[4][1]=='34')
    assert(dropped[3][2]=='[txAdmin] Restarting' and dropped[4][2]==dropped[3][2])
    events.playerConnecting('test',reason)
    assert(cancelled and refusal=='[txAdmin] Server is shutting down, try again in a few seconds.')
end
