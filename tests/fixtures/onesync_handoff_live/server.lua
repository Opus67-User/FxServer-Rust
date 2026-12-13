local players, id, entity, taken, step = {}, nil, nil, nil, 0
local sequence, samples = 0, {}

local function await(fn)
    local deadline = GetGameTimer() + 15000
    while not fn() do
        assert(GetGameTimer() < deadline, 'handoff timeout ' .. step)
        Wait(10)
    end
end

RegisterNetEvent('control:created', function(_, net)
    if tonumber(source) == players[2] then id = net end
end)
RegisterNetEvent('control:taken', function(tag)
    if tag == step then taken = tonumber(source) end
end)
RegisterNetEvent('control:transition', function(clock, generation, state)
    print(('TRACE|change|%d|%d|%s|%d|%d|%s'):format(step, GetGameTimer(), source, clock, generation, state))
end)
RegisterNetEvent('control:sampled', function(n, state, gen, x, clock)
    if n == sequence then
        samples[tonumber(source)] = {state, gen, x}
        print(('TRACE|sample|%d|%d|%d|%s|%d|%d|%s|%d|%d'):format(step, n, GetGameTimer(), source,
            clock, gen, state, x, NetworkGetEntityOwner(entity)))
    end
end)

local function sample()
    sequence, samples = sequence + 1, {}
    TriggerClientEvent('control:sample', -1, sequence)
    await(function() return samples[players[1]] and samples[players[2]] end)
    return samples, NetworkGetEntityOwner(entity)
end

local function run()
    Wait(2000)
    TriggerClientEvent('control:create', players[2], 'object', 'prop_roadcone02a')
    await(function() return id and id > 0 and NetworkGetEntityFromNetworkId(id) ~= 0 end)
    entity = NetworkGetEntityFromNetworkId(id)
    TriggerClientEvent('control:watch', -1, id)
    Wait(1300)
    for i = 1, 16 do
        step, taken = i, nil
        local owner = players[1 + (i - 1) % 2]
        local x = 202 + (i % 2) * 10
        TriggerClientEvent('control:take', owner, i, id)
        await(function() return taken == owner end)
        Wait(i % 4 < 2 and 850 or 100)
        SetEntityCoords(entity, x + 0.0, -936.0, 40.0, false, false, false, false)
        Wait(1100)
        local before, first = sample()
        local after, second = sample()
        local stable = first == owner and second == owner
        local dual = true
        for _, peer in ipairs(players) do
            local a, b = before[peer], after[peer]
            local expected = (peer == owner and '1/' or '0/') .. owner
            stable = stable and a[1] == expected and b[1] == expected and a[2] == b[2]
                and a[3] == x and b[3] == x
            dual = dual and a[1] == '1/' .. peer and b[1] == a[1] and a[2] == b[2]
        end
        print(('CHECK|%d|%d|%s|%s|%s'):format(i, owner, tostring(stable), tostring(dual),
            tostring(Entity(entity).state.probe == i)))
    end
    DeleteEntity(entity)
    print('CHECK|done')
end

RegisterNetEvent('control:ready', function()
    local peer = tonumber(source)
    if not players[1] then
        players[1] = peer
        print('PROBE|primary')
    elseif not players[2] and players[1] ~= peer then
        players[2] = peer
        CreateThread(run)
    end
end)
