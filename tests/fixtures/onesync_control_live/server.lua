local players, events, byHandle, byModel = {}, {}, {}, {}
local models = {object = 'prop_roadcone02a', car = 'blista', ped = 'a_m_m_business_01', cancel = 'prop_roadcone02b'}
for kind, name in pairs(models) do byModel[GetHashKey(name)] = kind end

local function await(timeout, predicate)
    local deadline = GetGameTimer() + timeout
    repeat
        if predicate() then return true end
        Wait(50)
    until GetGameTimer() >= deadline
    return false
end

local function get(fn, handle)
    local ok, value = pcall(fn, handle)
    if not ok then return 'error' end
    return tostring(value)
end

local function snapshot(handle)
    local id = get(NetworkGetNetworkIdFromEntity, handle)
    local resolves = tonumber(id) and get(NetworkGetEntityFromNetworkId, tonumber(id)) == tostring(handle)
    return table.concat({get(DoesEntityExist, handle), get(GetEntityType, handle), get(GetEntityModel, handle),
        get(NetworkGetEntityOwner, handle), get(NetworkGetFirstEntityOwner, handle), tostring(resolves or false)}, '/')
end

for _, name in ipairs({'entityCreating', 'entityCreated', 'entityRemoved'}) do
    AddEventHandler(name, function(handle)
        local kind = byHandle[handle] or byModel[tonumber(get(GetEntityModel, handle))]
        if not kind then return end
        byHandle[handle] = kind
        local tag = kind .. '.' .. name
        events[tag] = (events[tag] or 0) + 1
        print(('LIVE|%s|%d|%s'):format(tag, events[tag], snapshot(handle)))
        if name == 'entityCreating' and kind == 'cancel' then CancelEvent() end
        if name == 'entityRemoved' then
            byHandle[handle] = nil
            SetTimeout(500, function()
                print(('LIVE|%s.after|%s'):format(kind, tostring(DoesEntityExist(handle))))
            end)
        end
    end)
end

for _, name in ipairs({'playerEnteredScope', 'playerLeftScope'}) do
    AddEventHandler(name, function(data)
        print(('LIVE|%s|%s=%s|%s=%s'):format(name, type(data.player), data.player, type(data['for']), data['for']))
    end)
end

for _, name in ipairs({'onPlayerBucketChange', 'onEntityBucketChange'}) do
    AddEventHandler(name, function(target, new, old)
        print(('LIVE|%s|%s|%s|%s'):format(name, type(target), tostring(new), tostring(old)))
    end)
end

local expected, networkId, pending, taken, views

RegisterNetEvent('control:created', function(kind, id)
    if tonumber(source) == players[2] and kind == expected then networkId = id end
end)

RegisterNetEvent('control:taken', function(tag)
    if tag == pending and tonumber(source) == expected then taken = true end
end)

RegisterNetEvent('control:view', function(tag, state)
    if tag == pending and views then views[tonumber(source)] = state end
end)

local function record(tag)
    pending, views = tag, {}
    TriggerClientEvent('control:inspect', -1, tag, networkId)
    assert(await(5000, function() return views[players[1]] and views[players[2]] end), tag)
    local handle = NetworkGetEntityFromNetworkId(networkId)
    local server = 'absent'
    if handle ~= 0 and DoesEntityExist(handle) then
        server = ('%d/%d/%d/%s'):format(NetworkGetEntityOwner(handle), NetworkGetFirstEntityOwner(handle),
            math.floor(GetEntityCoords(handle).x + 0.5), tostring(Entity(handle).state.probe))
    end
    print(('PROBE|%s|%s|%s|%s'):format(tag, server, views[players[1]], views[players[2]]))
    return handle
end

local function take(tag, player)
    expected, pending, taken = player, tag, false
    TriggerClientEvent('control:take', player, tag, networkId)
    assert(await(5000, function() return taken end), tag)
    Wait(850)
    return record(tag)
end

local function run(kind)
    expected, networkId = kind, nil
    TriggerClientEvent('control:create', players[2], kind, models[kind])
    assert(await(14000, function() return networkId end) and networkId > 0, 'create ' .. kind)
    Wait(1400)
    local handle = record(kind .. '.initial')
    if kind ~= 'cancel' then
        assert(handle ~= 0, 'missing ' .. kind)
        take(kind .. '.first', players[1])
        SetEntityCoords(handle, 212.0, -936.0, 40.0, false, false, false, false)
        Wait(1100)
        record(kind .. '.move')
        take(kind .. '.back', players[2])
    end
    if handle ~= 0 then DeleteEntity(handle) end
    Wait(1200)
    record(kind .. '.deleted')
end

local function buckets()
    local prop = CreateObjectNoOffset(GetHashKey('prop_barrel_02a'), 204.0, -931.0, 40.0, true, true, false)
    local player = tostring(players[2])
    Wait(500)
    for _, bucket in ipairs({17, 17, -1, 0}) do
        SetEntityRoutingBucket(prop, bucket)
        print(('PROBE|object.bucket|%d|%d'):format(bucket, GetEntityRoutingBucket(prop)))
    end
    DeleteEntity(prop)
    for _, bucket in ipairs({17, 17, -1, 0}) do
        SetPlayerRoutingBucket(player, bucket)
        print(('PROBE|player.bucket|%d|%d'):format(bucket, GetPlayerRoutingBucket(player)))
        Wait(bucket == 17 and 1100 or 700)
    end
    Wait(1500)
end

local function departure()
    local entities = {}
    local kinds = {'object', 'ped', 'car'}
    for _, kind in ipairs(kinds) do
        expected, networkId = kind, nil
        TriggerClientEvent('control:create', players[2], kind, models[kind])
        assert(await(14000, function() return networkId end) and networkId > 0, 'create ' .. kind)
        Wait(900)
        entities[kind] = {networkId, record(kind .. '.joined')}
    end
    print('PROBE|disconnect')
    assert(await(45000, function() return GetNumPlayerIndices() == 1 end), 'disconnect required')
    Wait(2500)
    for _, kind in ipairs(kinds) do
        local id, handle = table.unpack(entities[kind])
        pending, views = kind .. '.remaining', {}
        TriggerClientEvent('control:inspect', players[1], pending, id)
        assert(await(5000, function() return views[players[1]] end), pending)
        local state = 'absent'
        if DoesEntityExist(handle) then
            state = ('%s/%s'):format(get(NetworkGetEntityOwner, handle), get(NetworkGetFirstEntityOwner, handle))
        end
        print(('PROBE|%s|%s|%s'):format(pending, state, views[players[1]]))
        if DoesEntityExist(handle) then DeleteEntity(handle) end
    end
    Wait(1200)
end

RegisterNetEvent('control:ready', function()
    local id = tonumber(source)
    if not players[1] then
        players[1] = id
        print('PROBE|primary')
    elseif not players[2] and players[1] ~= id then
        players[2] = id
        CreateThread(function()
            Wait(1000)
            for _, kind in ipairs({'object', 'ped', 'car', 'cancel'}) do run(kind) end
            buckets()
            if GetConvar('control_drop', '0') == '1' then departure() end
            print('PROBE|done')
        end)
    end
end)
