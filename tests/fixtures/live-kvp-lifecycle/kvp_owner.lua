local function report(phase)
    local handle = StartFindKvp('live:')
    local keys = {}
    if handle ~= -1 then
        while true do
            local key = FindKvp(handle)
            if not key then break end
            keys[#keys + 1] = key
        end
        EndFindKvp(handle)
    end
    table.sort(keys)
    local text = GetResourceKvpString('live:text')
    print(('KVP-LIVE|%s|%s|%d|%d|%d|%s'):format(
        phase, text and #text or 'nil', GetResourceKvpInt('live:number'),
        GetResourceKvpInt('live:stop'), GetResourceKvpInt('live:deleted'),
        table.concat(keys, ',')))
end

RegisterCommand('kvp_seed', function()
    SetResourceKvp('live:text', 'a\0b')
    SetResourceKvpIntNoSync('live:number', 41)
    SetResourceKvpInt('live:deleted', 2)
    DeleteResourceKvpNoSync('live:deleted')
    report('seed')
    local value = Citizen.InvokeNative(0x557B586A, 'live:number', Citizen.ResultAsInteger())
    TriggerEvent('kvp_fixture:seeded', value)
end, true)

AddEventHandler('onResourceStop', function(name)
    if name ~= GetCurrentResourceName() then return end
    SetResourceKvpIntNoSync('live:stop', GetResourceKvpInt('live:stop') + 1)
    FlushResourceKvp()
    report('stop')
end)

report('start')
