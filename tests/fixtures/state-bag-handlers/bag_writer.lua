RegisterCommand('bag_write_probe', function(_, args)
    if args[1] == 'seed' then
        GlobalState.probe = 10
    elseif args[1] == 'repeat' then
        GlobalState.probe = 10
    elseif args[1] == 'local' then
        GlobalState:set('probe', { ok = true, text = 'a\0b' }, false)
    elseif args[1] == 'delete' then
        GlobalState.probe = nil
    else
        GlobalState.probe = tonumber(args[1])
    end
    local value = GlobalState.probe
    print(('BAG-PROBE|after|%s|%s'):format(args[1], type(value) == 'table' and 'table' or tostring(value)))
end, true)
