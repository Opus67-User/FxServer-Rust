local joined, replies, sequence = {}, {}, 0
local names = {}

local function report(...)
    local fields = {'LIVE', ...}
    for i = 1, #fields do fields[i] = tostring(fields[i]) end
    print(table.concat(fields, '|'))
end

local function await(label, timeout, predicate)
    local deadline = GetGameTimer() + timeout
    while GetGameTimer() < deadline do
        local result = predicate()
        if result then return result end
        Wait(20)
    end
    report('timeout', label)
end

local function ask(target, ...)
    sequence = sequence + 1
    local id = sequence
    TriggerClientEvent('live:do', target, id, ...)
    await('reply ' .. (...), 30000, function() return replies[id] end)
    return replies[id] and replies[id][1]
end

local function describe(handle)
    return names[handle] or handle
end

RegisterNetEvent('live:done', function(id, value)
    replies[id] = {value}
end)

RegisterNetEvent('live:ready', function()
    joined[#joined + 1] = tonumber(source)
end)

AddEventHandler('onPedHealthChanged', function(ped, old, new, oldArmour, armour, attacker, weapon)
    report('health', describe(ped), old, new, oldArmour, armour, describe(attacker), weapon)
end)

AddEventHandler('onPedDeath', function(ped, attacker, weapon)
    report('death', describe(ped), describe(attacker), weapon)
end)

local function health(a, b)
    ask(a, 'friendly')
    ask(b, 'friendly')
    local own = GetPlayerPed(a)
    names[own], names[GetPlayerPed(b)] = 'A', 'B'
    ask(a, 'armour', nil, 40)
    Wait(1500)
    ask(a, 'health', nil, 170)
    Wait(1500)
    for i = 1, 2 do
        local id = ask(a, 'create', 'ped')
        local npc = await('npc', 10000, function()
            local handle = NetworkGetEntityFromNetworkId(id)
            return DoesEntityExist(handle) and handle
        end)
        names[npc] = 'NPC' .. i
        Wait(2500)
        if i == 1 then
            ask(a, 'armour', id, 25)
            Wait(1500)
            ask(a, 'health', id, 0)
        else
            report('shot', 'NPC2', ask(b, 'shoot', id))
        end
        Wait(2000)
    end
    report('shot', 'A', ask(b, 'shoot', NetworkGetNetworkIdFromEntity(own)))
    Wait(2500)
    report('pvp', 'server', GetEntityHealth(own), 'A', ask(a, 'dead'), 'B', ask(b, 'dead', NetworkGetNetworkIdFromEntity(own)))
end

local function bags(a, b)
    GlobalState.live = 'A'
    Wait(1200)
    GlobalState:set('live', 'B', false)
    for i = 1, 32 do GlobalState['churn' .. i] = 0 end
    GlobalState.victim = 'present'
    Wait(1500)
    report('bag', 'before', ask(a, 'bag', 'live'), ask(b, 'bag', 'live'), ask(b, 'bag', 'victim'))
    local running, started = true, GetGameTimer()
    CreateThread(function()
        local n = 0
        while running do
            n = n + 1
            for i = 1, 32 do GlobalState['churn' .. i] = n end
            Wait(0)
        end
    end)
    Wait(500)
    GlobalState.victim = nil
    Wait(1500)
    report('deletion', ask(a, 'bag', 'victim'), ask(b, 'bag', 'victim'))
    running = false
    report('churn', GetGameTimer() - started)
end

local function blips(a, b)
    for i = 1, 8300 do
        RemoveBlip(AddBlipForCoord(200.0, -900.0, 30.0))
        if i % 40 == 0 then Wait(0) end
    end
    local kept = AddBlipForCoord(210.0, -930.0, 30.0)
    SetBlipSprite(kept, 280)
    Wait(3000)
    report('blips', ask(a, 'blips', 280), ask(b, 'blips', 280), ask(a, 'blips', 1))
    return kept
end

CreateThread(function()
    await('two clients', 600000, function() return #joined >= 2 end)
    local a, b = joined[1], joined[2]
    report('clients', a, b)
    Wait(3000)
    bags(a, b)
    local kept = blips(a, b)
    local car = ask(a, 'create', 'car')
    Wait(2500)
    report('take', ask(b, 'take', car))
    Wait(1500)
    local handle = NetworkGetEntityFromNetworkId(car)
    report('owner', NetworkGetEntityOwner(handle) == b, NetworkGetFirstEntityOwner(handle) == a)
    ask(a, 'move', -1600.0, 2100.0, 120.0)
    Wait(5000)
    report('away', NetworkGetEntityOwner(handle) == b)
    report('reconnect', b)
    await('drop', 120000, function() return GetPlayerName(b) == nil end)
    Wait(1500)
    local exists = DoesEntityExist(handle)
    report('returned', exists, exists and NetworkGetEntityOwner(handle) == a)
    ask(a, 'move', 205.0, -935.0, 31.0)
    Wait(4000)
    report('resolved', ask(a, 'seen', car) == 'owner=' .. a)
    await('rejoin', 300000, function() return #joined >= 3 end)
    b = joined[3]
    Wait(2000)
    report('bag', 'late', ask(a, 'bag', 'live'), ask(b, 'bag', 'live'))
    GlobalState.live = 'B'
    Wait(1500)
    report('bag', 'after', ask(a, 'bag', 'live'), ask(b, 'bag', 'live'))
    report('blips', 'late', ask(b, 'blips', 280), ask(b, 'blips', 1))
    RemoveBlip(kept)
    Wait(1500)
    report('blips', 'removed', ask(a, 'blips', 280), ask(b, 'blips', 280))
    ask(b, 'move', 205.0, -930.0, 31.0)
    Wait(2500)
    health(a, b)
    report('done')
end)
