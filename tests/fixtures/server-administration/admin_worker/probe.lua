RegisterCommand('admin_worker_call', function(_, args)
    local label = args[1]
    SetTimeout(0, function()
        ExecuteCommand('admin_owned resource-' .. label)
        print('ADMIN|worker-done|' .. label)
    end)
end, false)

RegisterCommand('admin_worker_list', function()
    print('ADMIN|released|' .. #GetResourceCommands('admin_owner'))
end, false)
print('ADMIN|worker-ready')
