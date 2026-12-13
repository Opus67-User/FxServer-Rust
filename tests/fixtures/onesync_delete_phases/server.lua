local hash = 0x9c9a3be0
local watched = {}

local function sample(handle, reverse)
    local named, raw
    if reverse then
        raw = Citizen.InvokeNative(hash, handle)
        named = HasEntityBeenMarkedAsNoLongerNeeded(handle)
    else
        named = HasEntityBeenMarkedAsNoLongerNeeded(handle)
        raw = Citizen.InvokeNative(hash, handle)
    end
    return ('%s,%s,%s,%s'):format(tostring(named), tostring(raw),
        tostring(Citizen.InvokeNative(hash, handle, Citizen.ResultAsInteger())), tostring(DoesEntityExist(handle)))
end

local function read(handle, reverse)
    local ok, value = pcall(sample, handle, reverse)
    if ok then return value end
    assert(tostring(value):find('invalid entity', 1, true), tostring(value))
    return 'invalid'
end

AddEventHandler('entityRemoved', function(handle)
    if watched[handle] then
        print(('OBS|removed|%d|%s'):format(watched[handle], read(handle, false)))
        watched[handle] = nil
    end
end)

CreateThread(function()
    for i = 1, 8 do
        local car = CreateVehicleServerSetter(GetHashKey('adder'), 'automobile', 10.0, 10.0, 20.0, 0.0)
        assert(car ~= 0)
        watched[car] = i
        local before = read(car, false)
        DeleteEntity(car)
        local immediate = read(car, i % 2 == 0)
        local deadline = GetGameTimer() + 40
        for _ = 1, 80000 do
            if not DoesEntityExist(car) or GetGameTimer() >= deadline then break end
        end
        local pending = read(car, false)
        print(('OBS|pending|%d|%s'):format(i, pending))
        Wait(0)
        local nextTick = read(car, false)
        Wait(150)
        print(('OBS|phase|%d|%s|%s|%s|%s'):format(i, before, immediate, nextTick, read(car, false)))
    end
    print('OBS|done')
end)
