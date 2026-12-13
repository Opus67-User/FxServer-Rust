local entity, id
local function read(fn)
    local ok, value = pcall(fn, entity)
    return ok and tostring(value) or 'error'
end
local function view(stage)
    local function inPool()
        for _, entry in ipairs(GetAllObjects()) do
            if entry == entity then return true end
        end
        return false
    end
    local function x(handle) return math.floor(GetEntityCoords(handle).x + 0.5) end
    local function value(handle) return Entity(handle).state.last end
    print(table.concat({'CHECK', stage, read(DoesEntityExist), read(GetEntityType), read(GetEntityModel),
        read(NetworkGetEntityOwner), read(NetworkGetFirstEntityOwner), read(x),
        read(function(handle) return NetworkGetNetworkIdFromEntity(handle) == id end),
        tostring(NetworkGetEntityFromNetworkId(id) == entity), read(HasEntityBeenMarkedAsNoLongerNeeded),
        read(inPool), read(value), tostring(GetEntityFromStateBagName('entity:' .. id) == entity)}, '|'))
end
AddEventHandler('serverEntityCreated', function(handle)
    if handle == entity then view('created') end
end)
AddEventHandler('entityRemoved', function(handle)
    if handle == entity then
        view('removed')
        SetTimeout(600, function()
            view('after')
            print('CHECK|done')
        end)
    end
end)
CreateThread(function()
    Wait(500)
    entity = CreateObjectNoOffset(GetHashKey('prop_roadcone02a'), 202.0, -936.0, 40.0, true, true, false)
    id = NetworkGetNetworkIdFromEntity(entity)
    Entity(entity).state:set('last', 'seen', true)
    view('initial')
    Wait(800)
    view('before')
    DeleteEntity(entity)
    view('called')
end)
