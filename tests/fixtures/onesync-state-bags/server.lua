local event = 'fxrust:stateBagProbe:'
local report = 'STATE-BAG-PROBE|'
local ready = {}
local observations = {}
local running = false
local owner, observer, vehicle, entityBag, playerBag
local key = 'fxrustStateBagProbe'
local rateKey = 'fxrustStateBagRateProbe'
local rateAccepted = 0
local completed, rateRunning = false, false

local function log(case, ...)
    local fields = { report .. case, ... }
    for index = 2, #fields do fields[index] = tostring(fields[index]) end
    print(table.concat(fields, '|'))
end

local function wait_until(predicate)
    for _ = 1, 200 do
        if predicate() then return true end
        Wait(50)
    end
    return false
end

local function require_case(case, condition)
    if not condition then log('failed', case) end
    return condition
end

local function current_owner()
    return tonumber(NetworkGetEntityOwner(vehicle))
end

local function ask(player, case, netId, target, action, entityValue, playerValue)
    observations[case] = nil
    TriggerClientEvent(event .. 'step', player, case, netId, target, action, entityValue, playerValue)
    return require_case(case, wait_until(function()
        return observations[case] == player or observations[case] == false
    end) and observations[case] == player)
end

local function observe_change(label)
    return function(bag, changedKey, value, reserved, replicated)
        local kind
        local previous
        if bag == entityBag then
            kind = 'entity'
            previous = Entity(vehicle).state[key]
        elseif bag == playerBag then
            kind = 'player'
            previous = Player(owner).state[key]
        else
            return
        end
        log('change', label, kind, changedKey, tostring(value), tostring(previous), type(reserved), replicated)
    end
end

AddStateBagChangeHandler(key, nil, observe_change('key'))
AddStateBagChangeHandler(nil, nil, function(bag, changedKey, _, _, replicated)
    if rateRunning and bag == playerBag and replicated and changedKey:sub(1, #rateKey) == rateKey then
        rateAccepted = rateAccepted + 1
    end
end)

RegisterNetEvent(event .. 'ack', function(case, passed)
    local player = tonumber(source)
    if player == owner or player == observer then
        observations[case] = passed == true and player or false
    end
end)

local function probe()
    if not require_case('peds', wait_until(function()
        return GetPlayerPed(owner) ~= 0 and GetPlayerPed(observer) ~= 0
    end)) then return end

    local bucket = 71
    SetPlayerRoutingBucket(observer, bucket)
    local position = GetEntityCoords(GetPlayerPed(owner))
    vehicle = CreateVehicleServerSetter(GetHashKey('adder'), 'automobile', position.x + 4.0,
        position.y, position.z, 0.0)
    if not require_case('vehicle', vehicle ~= 0) then return end

    SetEntityOrphanMode(vehicle, 2)
    if not require_case('initial-owner', wait_until(function() return current_owner() == owner end)) then return end
    local netId = NetworkGetNetworkIdFromEntity(vehicle)
    entityBag = 'entity:' .. netId
    playerBag = 'player:' .. owner
    local filter = AddStateBagChangeHandler(key, entityBag, observe_change('bag'))

    Entity(vehicle).state:set(key .. ':ignored', 'ignored', true)
    Entity(vehicle).state:set(key, 'server', true)
    Player(owner).state:set(key, 'server-player', true)
    if not ask(owner, 'initial', netId, owner, 'observe', 'server', 'server-player') then return end
    if not ask(observer, 'out-of-scope', netId, owner, 'absent') then return end
    log('visibility', 'initial')

    SetPlayerRoutingBucket(observer, 0)
    if not ask(observer, 'first-replay', netId, owner, 'observe', 'server', 'server-player') then return end
    log('visibility', 'first-replay')

    if not ask(observer, 'non-owner', netId, owner, 'write-denied') then return end
    Wait(500)
    if not require_case('non-owner-write', Entity(vehicle).state[key] == 'server'
        and Player(owner).state[key] == 'server-player') then return end
    log('write', 'non-owner-denied')
    if not ask(owner, 'owner', netId, owner, 'write') then return end
    if not require_case('owner-write', wait_until(function()
        return Entity(vehicle).state[key] == 'owner' and Player(owner).state[key] == 'owner-player'
    end)) then return end
    if not ask(observer, 'owner-readback', netId, owner, 'observe', 'owner', 'owner-player') then return end
    log('write', 'owner-accepted')

    SetPlayerRoutingBucket(owner, bucket)
    if not require_case('migrated-owner', wait_until(function() return current_owner() == observer end)) then return end
    if not ask(observer, 'migrated', netId, owner, 'migrate') then return end
    if not require_case('migrated-write', wait_until(function()
        return Entity(vehicle).state[key] == 'migrated'
    end)) then return end
    log('write', 'migrated-owner-accepted')
    if not ask(owner, 'former-owner-out-of-scope', netId, owner, 'absent') then return end

    SetPlayerRoutingBucket(owner, 0)
    if not ask(owner, 'second-replay', netId, owner, 'observe', 'migrated', 'owner-player') then return end
    log('visibility', 'second-replay')

    RemoveStateBagChangeHandler(filter)
    Entity(vehicle).state:set(key, nil, true)
    Player(owner).state:set(key, nil, true)
    if not ask(owner, 'owner-deletion', netId, owner, 'observe') then return end
    if not ask(observer, 'observer-deletion', netId, owner, 'observe') then return end
    log('visibility', 'deleted')
    DeleteEntity(vehicle)
    if not require_case('entity-deletion', wait_until(function() return not DoesEntityExist(vehicle) end)) then return end
    completed = true
    log('complete', 'state')
end

RegisterNetEvent(event .. 'ready', function()
    local player = tonumber(source)
    if running or not player or ready[player] then return end
    ready[player] = true
    if not owner then
        owner = player
        return
    end
    observer = player
    running = true
    probe()
end)

AddEventHandler('playerDropped', function(reason)
    if rateRunning and tonumber(source) == owner then log('owner-dropped', reason, rateAccepted) end
end)

RegisterCommand('statebag_probe_rate', function(invoker, arguments)
    local count = tonumber(arguments[1])
    if invoker ~= 0 or not completed or rateRunning or not count
        or count < 1 or count > 250 or count % 1 ~= 0 then return end
    rateAccepted = 0
    rateRunning = true
    TriggerClientEvent(event .. 'rate', owner, count)
    SetTimeout(5000, function()
        log('rate-accepted', count, rateAccepted)
        rateRunning = false
    end)
end, true)

print('STATE-BAG-PROBE|ready')
