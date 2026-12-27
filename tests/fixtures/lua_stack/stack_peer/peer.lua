exports('call', function(callback) return callback() end)
exports('wait', function(callback) Wait(0) return callback() end)
exports('fail', function() error('peer failed') end)
AddEventHandler('stack_peer:call', function(callback) callback() end)
