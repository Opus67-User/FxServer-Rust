RegisterCommand('owned', function() print('command-owner handler first') end, false)
RegisterCommand('Mixed', function() print('command-owner mixed first') end, false)
RegisterCommand('locked', function() end, true)
RegisterCommand('open', function() end, false)
