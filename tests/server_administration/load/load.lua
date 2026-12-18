local events, shots, changed, seen, nshooters = 0, 0, 0, 0, 0
local positions, shooters = {}, {}

RegisterCommand('load_bucket', function(source, args)
    if tonumber(source) ~= 0 then return end
    local bucket = assert(tonumber(args[1]))
    for i = 2, #args do
        SetPlayerRoutingBucket(args[i], bucket)
        assert(GetPlayerRoutingBucket(args[i]) == bucket)
    end
    print('LOAD_BUCKET_READY')
end, true)

CreateThread(function()
    local last = GetGameTimer()
    local start = last
    local times, count, peak = {}, 0, 0
    local function percentile(p)
        local total = 0
        for ms = 0, math.min(peak, 10000) do
            total = total + (times[ms] or 0)
            if total * 100 >= p * count then return ms end
        end
    end
    while true do
        Wait(0)
        local now = GetGameTimer()
        local gap = now - last
        last = now
        peak = math.max(gap, peak)
        gap = math.min(gap, 10000)
        times[gap] = (times[gap] or 0) + 1
        count = count + 1
        if now - start >= 300000 then
            print(('TICK_WINDOW samples=%d p95_ms=%d p99_ms=%d max_ms=%d'):format(
                count, percentile(95), percentile(99), peak))
            times, count, peak, start = {}, 0, 0, now
        end
    end
end)

RegisterNetEvent('load:input')
AddEventHandler('load:input', function(sequence, sent)
    local player = source
    local ped = GetPlayerPed(player)
    local x = ped ~= 0 and GetEntityCoords(ped).x or 0
    if positions[player] == nil then
        seen = seen + 1
    elseif positions[player] ~= x then
        changed = changed + 1
    end
    positions[player] = x
    events = events + 1
    TriggerClientEvent('load:out', player, sequence, sent, x)
end)

AddEventHandler('weaponDamageEvent', function(player)
    shots = shots + 1
    if not shooters[player] then
        nshooters = nshooters + 1
        shooters[player] = true
    end
end)

CreateThread(function()
    while true do
        Wait(1000)
        print(('TOTAL events=%d damage=%d changed=%d seen=%d shooters=%d'):format(
            events, shots, changed, seen, nshooters))
    end
end)
