AddEventHandler('kvp_fixture:seeded', function(value)
    print(('KVP-LIVE|event|%d|%d'):format(value, GetConvarInt('kvp_fixture_round', -1)))
end)

RegisterCommand('kvp_observe', function()
    local handle = StartFindKvp('live:')
    local first
    if handle ~= -1 then
        first = FindKvp(handle)
        EndFindKvp(handle)
    end
    print(('KVP-LIVE|observer|%s|%d|%s|%d'):format(
        tostring(GetResourceKvpString('live:text')), GetResourceKvpInt('live:number'),
        tostring(first), GetConvarInt('kvp_fixture_round', -1)))
end, true)

local baseline
RegisterCommand('kvp_snapshot', function(_, args)
    if args[1] == 'seed' then
        baseline = {}
        for i = 0, GetNumResources() - 1 do
            baseline[i + 1] = GetResourceByFindIndex(i)
        end
        print('KVP-LIVE|snapshot|seed|' .. tostring(#baseline > 0))
    elseif args[1] == 'cached' then
        local unchanged = true
        for i, name in ipairs(baseline) do
            unchanged = unchanged and GetResourceByFindIndex(i - 1) == name
        end
        print(('KVP-LIVE|snapshot|cached|%s|%s'):format(
            tostring(unchanged), tostring(GetResourceByFindIndex(#baseline) == nil)))
    elseif args[1] == 'refresh' then
        local count = GetNumResources()
        local found = false
        for i = 0, count - 1 do
            found = found or GetResourceByFindIndex(i) == 'kvp_new_resource'
        end
        print(('KVP-LIVE|snapshot|refresh|%d|%s|%s'):format(
            count - #baseline, tostring(found), tostring(GetResourceByFindIndex(count) == nil)))
    end
end, true)
