local as_object = Citizen.ResultAsObject2(function() end)

local function check_pool(label, ...)
    local named = GetAllObjects()
    local hashed = Citizen.InvokeNative(0x6886C3FE, as_object)
    local objects = GetGamePool('CObject')
    local net_objects = GetGamePool('CNetObject')
    local count = select('#', ...)
    assert(type(named) == 'table' and type(hashed) == 'table')
    assert(#named == count and #hashed == count)
    assert(#objects == count and #net_objects == count)
    for index = 1, count do
        local expected = select(index, ...)
        assert(named[index] == expected and hashed[index] == expected)
        assert(objects[index] == expected and net_objects[index] == expected)
    end
    print(('OBJECT-POOL|%s|%d'):format(label, count))
end

local function wait_for_pool_size(expected)
    local deadline = GetGameTimer() + 2000
    while #GetAllObjects() ~= expected and GetGameTimer() < deadline do
        Wait(0)
    end
end

local function finish()
    fixture_verified = true
    print('OBJECT-POOL|done')
end

assert(select('#', GetAllObjects()) == 1)
assert(select('#', Citizen.InvokeNative(0x6886C3FE, as_object)) == 1)
check_pool('empty')

if GetConvar('object_pool_spawn', 'false') == 'true' then
    local first = CreateObjectNoOffset(0xb7d06f24, 0, 0, 0, true, true, false)
    local vehicle = CreateVehicleServerSetter(0xb779a091, 'automobile', 0, 0, 0, 0)
    local second = CreateObjectNoOffset(0xb7d06f24, 1, 0, 0, true, true, false)
    assert(first > 0 and vehicle > 0 and second > 0)
    SetEntityRoutingBucket(second, 1)
    check_pool('created', first, second)
    DeleteEntity(first)
    check_pool('first-delete-immediate', first, second)
    DeleteEntity(first)
    CreateThread(function()
        wait_for_pool_size(1)
        check_pool('one-deleted', second)
        DeleteEntity(second)
        wait_for_pool_size(0)
        check_pool('both-deleted')
        finish()
    end)
else
    finish()
end
