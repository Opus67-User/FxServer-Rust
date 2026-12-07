local prefix = 'fxrust:objectPool:'
local players, ready = {}, {}
local ids, handles = {}, {}
local observations = {}
local creating, stage, running
local as_object = Citizen.ResultAsObject2(function() end)

local function record(case, ...)
    local fields = { ... }
    for index, value in ipairs(fields) do fields[index] = tostring(value) end
    print(('OBJECT-LIVE|%s|%s'):format(case, table.concat(fields, '|')))
end

local function wait_for(predicate)
    local deadline = GetGameTimer() + 15000
    repeat
        if predicate() then return true end
        Wait(25)
    until GetGameTimer() >= deadline
    return false
end

local function summary(pool)
    local order = {}
    for index, handle in ipairs(pool) do
        order[index] = handle == handles[1] and '1' or handle == handles[2] and '2' or '?'
    end
    return ('%d:%s'):format(#pool, table.concat(order))
end

local function pool_results()
    return {
        summary(GetAllObjects()),
        summary(Citizen.InvokeNative(0x6886C3FE, as_object)),
        summary(GetGamePool('CObject')),
        summary(GetGamePool('CNetObject')),
    }
end

local function await_pool(label, expected)
    local results
    local matched = wait_for(function()
        results = pool_results()
        return table.concat(results, '|') == table.concat({ expected, expected, expected, expected }, '|')
    end)
    record(label, table.unpack(results))
    assert(matched, label)
end

local function delete_during_callback(label, handle, before, remaining, after)
    local initial = summary(GetAllObjects())
    assert(initial == before, label .. ' initial pool')
    DeleteEntity(handle)

    local deadline = GetGameTimer() + 120
    while #GetAllObjects() ~= remaining and GetGameTimer() < deadline do end

    local results = pool_results()
    record(label, initial, table.unpack(results))
    for _, result in ipairs(results) do
        assert(result == after, label .. ' did not finish during the Lua callback')
    end
end

local function observe_on_both(label)
    stage = label
    observations = {}
    for _, player in ipairs(players) do
        TriggerClientEvent(prefix .. 'observe', player, label, ids[1], ids[2])
    end
    wait_for(function() return observations[players[1]] ~= nil and observations[players[2]] ~= nil end)
    local first, second = observations[players[1]] == true, observations[players[2]] == true
    record(label .. '-clients', first, second)
    assert(first and second, label .. ' client visibility')
end

local function run()
    local count = GetNumPlayerIndices()
    record('players', count)
    assert(count == 2, 'two connected players')
    await_pool('empty', '0:')
    for index, player in ipairs(players) do
        creating = index
        TriggerClientEvent(prefix .. 'create', player, index)
        assert(wait_for(function()
            if not ids[index] then return false end
            local handle = NetworkGetEntityFromNetworkId(ids[index])
            if handle == 0 then return false end
            handles[index] = handle
            return true
        end), 'client object ' .. index)
        local handle = handles[index]
        local kind, owner = GetEntityType(handle), NetworkGetFirstEntityOwner(handle)
        assert(kind == 3 and owner == player,
            ('client object %d had type %s and first owner %s, expected type 3 and owner %d')
                :format(index, tostring(kind), tostring(owner), player))
        record('owner-' .. index, true)
    end
    await_pool('created', '2:12')
    observe_on_both('created')

    delete_during_callback('server-delete-in-callback', handles[1], '2:12', 1, '1:2')
    await_pool('server-deleted', '1:2')
    observe_on_both('server-deleted')

    delete_during_callback('second-delete-in-callback', handles[2], '1:2', 0, '0:')
    await_pool('both-deleted', '0:')
    observe_on_both('both-deleted')
    assert(GetNumPlayerIndices() == 2, 'two players stayed connected')
    record('complete', true)
end

RegisterNetEvent(prefix .. 'created', function(id)
    if creating and tonumber(source) == players[creating] and type(id) == 'number' and id > 0 then
        ids[creating] = id
    end
end)

RegisterNetEvent(prefix .. 'observed', function(label, passed)
    local player = tonumber(source)
    if ready[player] and stage == label and type(passed) == 'boolean' then observations[player] = passed end
end)

RegisterNetEvent(prefix .. 'ready', function()
    local player = tonumber(source)
    if not player or running or ready[player] then return end
    ready[player] = true
    players[#players + 1] = player
    if #players == 2 then
        running = true
        CreateThread(run)
    end
end)
