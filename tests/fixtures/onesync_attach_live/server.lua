local observer, owner, parent, child, a, b, pickup
local stage, stepped, views
local shapes = {}
local transitions = {}
for i, point in ipairs({{220.0, -928.0}, {227.0, -928.0}, {220.0, -921.0}}) do
    shapes[CreateColshapeSphere(point[1], point[2], 45.0, 2.5)] = tostring(i)
end

local function waitFor(test, label)
    local deadline = GetGameTimer() + 15000
    while not test() do
        assert(GetGameTimer() < deadline, label)
        Wait(50)
    end
end

local function change(entity, area, direction)
    if entity == child and shapes[area] then
        local id = shapes[area]
        transitions[id] = (transitions[id] or '') .. direction
    end
end
AddEventHandler('onColshapeEnter', function(entity, area) change(entity, area, '+') end)
AddEventHandler('onColshapeExit', function(entity, area) change(entity, area, '-') end)
AddEventHandler('entityCreated', function(entity)
    if stage == 'placement' and GetNetTypeFromEntity(entity) == 8 then pickup = entity end
end)

RegisterNetEvent('link:pair', function(first, second)
    if tonumber(source) == owner then a, b = first, second end
end)
RegisterNetEvent('link:stepped', function(tag)
    if tonumber(source) == owner and stage == tag then stepped = true end
end)
RegisterNetEvent('link:view', function(tag, result)
    if tag == stage then views[tonumber(source)] = result end
end)

local function step(name)
    stage, stepped, views = name, false, {}
    TriggerClientEvent('link:step', owner, name)
    waitFor(function() return stepped end, name)
    Wait(1400)
end

local function sample(name)
    step(name)
    if name == 'base' then
        waitFor(function()
            if not a or not b then return false end
            parent, child = NetworkGetEntityFromNetworkId(a), NetworkGetEntityFromNetworkId(b)
            return parent ~= 0 and child ~= 0
        end, 'resolve')
    end
    TriggerClientEvent('link:inspect', -1, stage, a, b)
    waitFor(function() return views[owner] and views[observer] end, name .. ' inspect')
    local p = GetEntityCoords(child)
    local server = ('%d/%d/%d/%s'):format(math.floor(GetEntityCoords(parent).x + 0.5),
        math.floor(p.x + 0.5), math.floor(p.y + 0.5), tostring(GetEntityAttachedTo(child) == parent))
    local hashed = Citizen.InvokeNative(0xFE1589F9, child, Citizen.ResultAsInteger()) == parent
    print(('CHECK|%s|%s|%s|%s|%s'):format(name, server, tostring(hashed), views[owner], views[observer]))
end

local function describe(value)
    return type(value) .. '=' .. tostring(value)
end

local function placement(name)
    local asObject = Citizen.ResultAsObject2(function() end)
    local exists = DoesEntityExist(pickup)
    local byHash = Citizen.InvokeNative(0x3AC90869, pickup)
    local integer = Citizen.InvokeNative(0x3AC90869, pickup, Citizen.ResultAsInteger())
    print(('CHECK|%s|%s|%s|%s'):format(name, describe(exists), describe(byHash), describe(integer)))
    print(('CHECK|%s.pool|%d|%d|%d|%d'):format(name, #GetAllObjects(),
        #Citizen.InvokeNative(0x6886C3FE, asObject), #GetGamePool('CObject'), #GetGamePool('CNetObject')))
end

local function run()
    Wait(1800)
    for _, action in ipairs({'base', 'attach', 'move', 'rotate', 'restore', 'away', 'return', 'detach', 'independent'}) do
        sample(action)
    end
    DeleteEntity(child)
    DeleteEntity(parent)
    Wait(1500)
    print(('CHECK|deleted|%s|%s'):format(tostring(DoesEntityExist(child)), tostring(DoesEntityExist(parent))))
    for i = 1, 3 do
        print(('CHECK|area.%d|%s'):format(i, transitions[tostring(i)] or 'none'))
    end
    step('placement')
    waitFor(function() return pickup end, 'placement')
    print(('CHECK|type|%d|%d|%s'):format(GetNetTypeFromEntity(pickup), GetEntityType(pickup),
        tostring(NetworkGetFirstEntityOwner(pickup) == owner)))
    placement('live')
    DeleteEntity(pickup)
    Wait(1500)
    placement('removed')
    step('finish')
    print('CHECK|done')
end

RegisterNetEvent('link:ready', function()
    local id = tonumber(source)
    if not observer then
        observer = id
        print('PROBE|primary')
    elseif id ~= observer and not owner then
        owner = id
        CreateThread(run)
    end
end)
