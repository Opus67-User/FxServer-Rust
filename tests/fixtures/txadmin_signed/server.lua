AddEventHandler('txAdmin:events:adminAuth', function(d) print('TEST|auth|'..d.netid..'|'..tostring(d.isAdmin)) end)
AddEventHandler('txAdmin:events:scheduledRestart',function(d) print('TEST|restart|'..d.secondsRemaining) end)
AddEventHandler('txAdmin:events:serverShuttingDown',function() print('TEST|shutdown') end)
AddEventHandler('playerDropped',function() print('TEST|dropped|'..source) end)
AddEventHandler('playerJoining',function() print('TEST|joining|'..source..'|'..GetNumPlayerTokens(source)) end)
RegisterNetEvent('trace:received',function(t)
    if t=='joined' or t=='warning' or t=='countdown' then print('TEST|received|'..source..'|'..t) end
end)
