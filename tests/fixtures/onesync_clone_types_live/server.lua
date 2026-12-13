local players, roles = {}, {}
local current, doorId, trainIds
local trainResponses = {}
local atTrack = {}
local water = {}
local mutual = {}

local function row(name, ...)
    local fields = {...}
    for index, value in ipairs(fields) do fields[index] = tostring(value) end
    print('CLONE-TYPES|' .. name .. '|' .. table.concat(fields, '|'))
end

local function waitUntil(check, duration)
    local deadline = GetGameTimer() + duration
    repeat
        if check() then return true end
        Wait(100)
    until GetGameTimer() >= deadline
    return false
end

local function exists(entity)
    if not entity or entity == 0 then return false end
    local value = DoesEntityExist(entity)
    return value == true or value == 1
end

local function entityFor(id)
    return id > 0 and NetworkGetEntityFromNetworkId(id) or 0
end

local function positionNear(entity, x, y)
    local position = GetEntityCoords(entity)
    return math.abs(position.x - x) <= 5 and math.abs(position.y - y) <= 5
end

local function inspect(phase, id, model, kind, x, y)
    current = {phase = phase, id = id, responses = {}}
    for _, player in ipairs(players) do
        TriggerClientEvent('cloneTypes:inspect', player, phase, id, model, kind, x, y)
    end
    local responses = current.responses
    waitUntil(function() return responses[1] ~= nil and responses[2] ~= nil end, 12000)
    current = nil
    return responses[1] == true, responses[2] == true
end

local function changeController(entity, owner, linkedEntity)
    if not roles[owner] then return false end
    local nextOwner = players[3 - roles[owner]]
    SetPlayerRoutingBucket(owner, 5)
    local changed = waitUntil(function()
        return exists(entity) and tonumber(NetworkGetEntityOwner(entity)) == nextOwner
            and (not linkedEntity or (exists(linkedEntity)
                and tonumber(NetworkGetEntityOwner(linkedEntity)) == nextOwner))
    end, 10000)
    SetPlayerRoutingBucket(owner, 0)
    Wait(1200)
    return changed
end

local function compareEntity(label, kind, entity, model, x, y)
    if not exists(entity) then
        row('entity', label, 'unavailable')
        return
    end
    local id = NetworkGetNetworkIdFromEntity(entity)
    if id <= 0 then
        row('entity', label, 'no-network-id')
        return
    end
    local valid = GetEntityModel(entity) == model and GetEntityType(entity) == kind and positionNear(entity, x, y)
    if kind == 2 then valid = valid and GetVehicleType(entity) == label end
    local first, second = inspect('visible', id, model, kind, x, y)
    local owner = tonumber(NetworkGetEntityOwner(entity))
    print(('CLONE-TYPES-DETAIL|%s|%s|%s|%s'):format(label, tostring(GetEntityCoords(entity)),
        tostring(owner), tostring(exists(entityFor(id)))))
    row('entity', label, valid, first, second, roles[owner] ~= nil)
    if label == 'trailer' then
        local changed = changeController(entity, owner)
        row('owner', label, changed, exists(entityFor(id)))
    end
    DeleteEntity(entity)
    local gone = waitUntil(function() return not exists(entityFor(id)) end, 10000)
    first, second = inspect('removed', id, model, kind, x, y)
    row('removed', label, gone, first, second)
end

local function compareTrain()
    for _, player in ipairs(players) do TriggerClientEvent('cloneTypes:track', player) end
    if not waitUntil(function() return atTrack[1] and atTrack[2] end, 22000) then
        row('train', 'track-unavailable')
        return
    end
    TriggerClientEvent('cloneTypes:makeTrain', players[1])
    if not waitUntil(function() return trainIds ~= nil end, 25000) or trainIds[1] == 0 or trainIds[2] == 0 then
        row('train', 'creation-unavailable')
        return
    end
    local firstId, secondId = table.unpack(trainIds)
    local engine, carriage
    local linked = waitUntil(function()
        engine, carriage = entityFor(firstId), entityFor(secondId)
        if not exists(engine) or not exists(carriage) then return false end
        return GetTrainCarriageEngine(carriage) == engine
            and (GetTrainForwardCarriage(engine) == carriage or GetTrainBackwardCarriage(engine) == carriage)
    end, 16000)
    local engineExists, carriageExists = exists(engine), exists(carriage)
    local owner = engineExists and tonumber(NetworkGetEntityOwner(engine)) or -1
    trainResponses = {}
    for _, player in ipairs(players) do TriggerClientEvent('cloneTypes:inspectTrain', player, firstId, secondId, false) end
    waitUntil(function() return trainResponses[1] ~= nil and trainResponses[2] ~= nil end, 16000)
    row('train', 'linked', engineExists, carriageExists, linked, roles[owner] == 1,
        trainResponses[1] == true, trainResponses[2] == true)
    if not engineExists then return end
    if GetConvar('train_handoff', '0') == '1' then
        local function view(phase)
            local function controller(handle)
                return exists(handle) and roles[tonumber(NetworkGetEntityOwner(handle))] or 0
            end
            print(('CHECK|%s|%d|%d'):format(phase, controller(engine), controller(carriage)))
        end
        view('linked')
        for role, id in ipairs({secondId, firstId}) do
            TriggerClientEvent('cloneTypes:takeTrain', players[3 - role], id)
            Wait(4200)
            view(role == 1 and 'carriage' or 'engine')
        end
        local departing = roles[tonumber(NetworkGetEntityOwner(engine))]
        assert(departing, 'train owner missing')
        print('PROBE|disconnect|' .. departing)
        assert(waitUntil(function() return GetNumPlayerIndices() == 1 end, 45000), 'disconnect train owner')
        Wait(3000)
        view('survivor')
        local survivor = 3 - departing
        trainResponses = {}
        TriggerClientEvent('cloneTypes:inspectTrain', players[survivor], firstId, secondId, false)
        waitUntil(function() return trainResponses[survivor] ~= nil end, 15000)
        print('CHECK|visible|' .. tostring(trainResponses[survivor] == true))
        if exists(engine) then DeleteTrain(engine) end
        Wait(2000)
        view('deleted')
        return
    end
    row('owner', 'train', changeController(engine, owner, carriage))
    DeleteTrain(engine)
    local gone = waitUntil(function() return not exists(entityFor(firstId)) and not exists(entityFor(secondId)) end, 13000)
    trainResponses = {}
    for _, player in ipairs(players) do TriggerClientEvent('cloneTypes:inspectTrain', player, firstId, secondId, true) end
    waitUntil(function() return trainResponses[1] ~= nil and trainResponses[2] ~= nil end, 16000)
    row('train', 'removed', gone, trainResponses[1] == true, trainResponses[2] == true)
end

local function compare()
    if GetConvar('train_handoff', '0') == '1' then
        Wait(2500)
        compareTrain()
        print('CHECK|done')
        return
    end
    local model = GetHashKey('dinghy')
    for _, player in ipairs(players) do TriggerClientEvent('cloneTypes:mutual', player) end
    if not waitUntil(function() return mutual[1] and mutual[2] end, 18000) then
        row('mutual', 'unavailable')
        row('done', 'true')
        return
    end
    Wait(1500)
    local types = {{'boat', 'dinghy'}, {'heli', 'frogger'}, {'plane', 'dodo'}, {'trailer', 'trailers'}}
    for index, item in ipairs(types) do
        local label, name = table.unpack(item)
        local model, x, y = GetHashKey(name), 211.0 + index * 3, -946.0
        local vehicle = CreateVehicleServerSetter(model, label, x, y, 31.0, 0.0)
        compareEntity(label, 2, vehicle, model, x, y)
    end
    local objectModel = GetHashKey('prop_barrel_02a')
    local object = CreateObjectNoOffset(objectModel, 208.0, -932.0, 31.0, true, true, false)
    compareEntity('object', 3, object, objectModel, 208.0, -932.0)
    TriggerClientEvent('cloneTypes:makeDoor', players[1])
    if waitUntil(function() return doorId ~= nil end, 16000) and doorId > 0 then
        waitUntil(function() return exists(entityFor(doorId)) end, 9500)
        compareEntity('door', 3, entityFor(doorId), GetHashKey('v_ilev_bk_vaultdoor'), 208.0, -929.0)
    else
        row('entity', 'door', 'unavailable')
    end
    compareTrain()
    row('water', 'start')
    for _, player in ipairs(players) do TriggerClientEvent('cloneTypes:water', player) end
    if waitUntil(function() return water[1] and water[2] end, 20000)
        and water[1] < 2 and water[2] < 2 and math.abs(water[1] - water[2]) < 0.5 then
        Wait(2000)
        local x, y = -796.64, -1502.6
        local boat = CreateVehicleServerSetter(model, 'boat', x, y, water[1] + 0.8, 111.5)
        compareEntity('boat', 2, boat, model, x, y)
    else
        row('water', 'unavailable')
    end
    row('done', 'true')
end

RegisterNetEvent('cloneTypes:ready', function()
    local player = tonumber(source)
    if not player or #players == 2 or roles[player] then return end
    players[#players + 1] = player
    roles[player] = #players
    row('client-ready', roles[player])
    if #players == 1 and GetConvar('train_handoff', '0') == '1' then print('PROBE|primary') end
    if #players == 2 then CreateThread(compare) end
end)

RegisterNetEvent('cloneTypes:observation', function(phase, id, observed)
    local role = roles[tonumber(source)]
    if role and current and phase == current.phase and id == current.id and current.responses[role] == nil then
        current.responses[role] = observed == true
    end
end)

RegisterNetEvent('cloneTypes:door', function(id)
    if tonumber(source) == players[1] and type(id) == 'number' and id >= 0 and id <= 8191 then doorId = id end
end)

RegisterNetEvent('cloneTypes:atTrack', function(ready)
    local role = roles[tonumber(source)]
    if role then atTrack[role] = ready == true end
end)

RegisterNetEvent('cloneTypes:waterReady', function(height)
    local role = roles[tonumber(source)]
    if role and type(height) == 'number' then water[role] = height end
end)

RegisterNetEvent('cloneTypes:mutualReady', function(ready)
    local role = roles[tonumber(source)]
    if role then mutual[role] = ready == true end
end)

RegisterNetEvent('cloneTypes:train', function(first, second)
    if tonumber(source) ~= players[1] or type(first) ~= 'number' or type(second) ~= 'number' then return end
    if first >= 0 and second >= 0 and first <= 8191 and second <= 8191 then trainIds = {first, second} end
end)

RegisterNetEvent('cloneTypes:trainObservation', function(_, observed)
    local role = roles[tonumber(source)]
    if role then trainResponses[role] = observed == true end
end)

print('CLONE-TYPES|ready')
