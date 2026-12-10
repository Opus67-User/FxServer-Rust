local model = GetHashKey('a_m_m_business_01')
local vehicleModel = GetHashKey('blista')
local objectModel = GetHashKey('prop_barrel_02a')
local players = {}
local roles = {}
local observed = {}
local placement
local phase

local function row(name, ...)
    local fields = {...}
    for index, value in ipairs(fields) do fields[index] = tostring(value) end
    print('ENTITY-PLACEMENT|' .. name .. '|' .. table.concat(fields, '|'))
end

local function waitUntil(check, timeout)
    local limit = GetGameTimer() + timeout
    repeat
        if check() then return true end
        Wait(100)
    until GetGameTimer() >= limit
    return false
end

local function positiveNetId(entity)
    if entity == 0 then return 0 end
    local exists = DoesEntityExist(entity)
    if exists ~= 1 and exists ~= true then return 0 end
    return NetworkGetNetworkIdFromEntity(entity)
end

local function sendPhase(name, ...)
    phase = name
    observed = {}
    for _, player in ipairs(players) do
        TriggerClientEvent('placement:inspect', player, name, ...)
    end
end

local function reportBoth(name)
    if not waitUntil(function() return observed[players[1]] and observed[players[2]] end, 30000) then
        row('failure', name, 'missing-client-observations')
        return false
    end
    local passed = true
    for role, player in ipairs(players) do
        row(name, role, table.unpack(observed[player]))
        for _, result in ipairs(observed[player]) do
            passed = passed and result
        end
    end
    return passed
end

local function positionNear(entity, x, y, z, tolerance)
    local coords = GetEntityCoords(entity)
    return math.abs(coords.x - x) <= tolerance and math.abs(coords.y - y) <= tolerance
        and math.abs(coords.z - z) <= tolerance
end

local function compare()
    local ped = CreatePed(4, model, 199.0, -932.0, 30.7, 0.0, true, true)
    local vehicle = CreateVehicleServerSetter(vehicleModel, 'automobile', 204.0, -937.0, 30.2, 150.0)
    local pedId, vehicleId = positiveNetId(ped), positiveNetId(vehicle)
    if pedId <= 0 or vehicleId <= 0 then
        row('failure', 'creation', pedId > 0, vehicleId > 0)
        return
    end
    row('created', GetEntityType(ped) == 1 and GetEntityModel(ped) == model,
        GetEntityType(vehicle) == 2 and GetEntityModel(vehicle) == vehicleModel)
    sendPhase('streamed', pedId, vehicleId)
    local streamed = reportBoth('streamed')

    phase = 'placing'
    TriggerClientEvent('placement:place', players[1])
    local objects = waitUntil(function()
        if not placement then return false end
        local offset = NetworkGetEntityFromNetworkId(placement.offset)
        local exact = NetworkGetEntityFromNetworkId(placement.exact)
        return offset ~= 0 and exact ~= 0
    end, 25000)
    local positioned = false
    if objects then
        local offset = NetworkGetEntityFromNetworkId(placement.offset)
        local exact = NetworkGetEntityFromNetworkId(placement.exact)
        local models = GetEntityType(offset) == 3 and GetEntityModel(offset) == objectModel
            and GetEntityType(exact) == 3 and GetEntityModel(exact) == objectModel
        local owner = tonumber(NetworkGetEntityOwner(offset)) == players[1]
            and tonumber(NetworkGetEntityOwner(exact)) == players[1]
        local positions = waitUntil(function()
            return positionNear(offset, 201.0, -929.0, placement.offsetZ, 0.1)
                and positionNear(exact, 203.0, -929.0, placement.exactZ, 0.1)
        end, 12000)
        row('object-server', models, owner, positions)
        sendPhase('objects', placement.offset, placement.exact, placement.offsetZ, placement.exactZ)
        positioned = reportBoth('objects') and models and owner and positions
    else
        row('failure', 'objects', 'missing-clones')
    end

    local seatedPed = CreatePedInsideVehicle(vehicle, 4, model, -1, true, true)
    local seatedId
    local resolved = waitUntil(function()
        seatedId = positiveNetId(seatedPed)
        return seatedId > 0
    end, 20000)
    local seated = false
    if resolved then
        local mapping = NetworkGetEntityFromNetworkId(seatedId) == seatedPed
            and GetEntityType(seatedPed) == 1 and GetEntityModel(seatedPed) == model
        sendPhase('seat', vehicleId, seatedId)
        seated = reportBoth('seat')
        local occupancy = waitUntil(function()
            return GetPedInVehicleSeat(vehicle, -1) == seatedPed and GetVehiclePedIsIn(seatedPed, false) == vehicle
        end, 12000)
        row('seat-server', mapping, occupancy)
        seated = seated and mapping and occupancy
    else
        row('failure', 'seat', 'unresolved-clone')
    end

    if resolved then DeleteEntity(seatedPed) end
    if objects then
        DeleteEntity(NetworkGetEntityFromNetworkId(placement.offset))
        DeleteEntity(NetworkGetEntityFromNetworkId(placement.exact))
    end
    DeleteEntity(vehicle)
    DeleteEntity(ped)
    row('done', streamed, positioned, seated)
end

RegisterNetEvent('placement:ready', function()
    local player = tonumber(source)
    if not player or #players == 2 or roles[player] then return end
    players[#players + 1] = player
    roles[player] = #players
    row('client-ready', roles[player])
    if #players == 2 then CreateThread(compare) end
end)

RegisterNetEvent('placement:observation', function(name, first, second, third)
    local player = tonumber(source)
    if roles[player] and name == phase and not observed[player] then
        observed[player] = {first == true, second == true, third == true}
    end
end)

RegisterNetEvent('placement:placed', function(offset, exact, offsetZ, exactZ)
    if phase ~= 'placing' or tonumber(source) ~= players[1] or placement then return end
    if type(offset) ~= 'number' or type(exact) ~= 'number' or offset <= 0 or exact <= 0 or offset == exact
        or type(offsetZ) ~= 'number' or type(exactZ) ~= 'number'
        or not (math.abs(exactZ - 31.0) <= 0.075 and offsetZ > exactZ + 0.1 and offsetZ < exactZ + 3.0) then
        row('failure', 'objects', 'invalid-local-placement')
        return
    end
    placement = {offset = offset, exact = exact, offsetZ = offsetZ, exactZ = exactZ}
end)

print('ENTITY-PLACEMENT|ready')
