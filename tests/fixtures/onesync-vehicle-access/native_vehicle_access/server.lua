local function record(case, fn, ...)
    local result = table.pack(fn(...))
    local fields = { 'VEHICLE-ACCESS', case, tostring(result.n) }
    for index = 1, result.n do
        fields[#fields + 1] = type(result[index]) .. '=' .. tostring(result[index])
    end
    print(table.concat(fields, '|'))
end

local function run(phase, ped, vehicle)
    local call = function(label, fn, ...) record(phase .. '.' .. label, fn, ...) end
    local hash = Citizen.InvokeNative
    call('set', SetPedIntoVehicle, ped, vehicle, -1)
    call('set.hash', hash, 0x07500c79, ped, vehicle, 2)
    call('warp', TaskWarpPedIntoVehicle, ped, vehicle, 3)
    call('warp.hash', hash, 0x65d4a35d, ped, vehicle, -2)
    call('enter', TaskEnterVehicle, ped, vehicle, 5000, -1, 1.5, 8, 44)
    call('enter.hash', hash, 0xb8689b4e, ped, vehicle, -1, 3, 0.75, 16, -99)
    call('leave-any', TaskLeaveAnyVehicle, ped, 300, 16)
    call('leave-any.hash', hash, 0xdbdd79fa, ped, -1, 0)
    call('leave', TaskLeaveVehicle, ped, vehicle, 256)
    call('leave.hash', hash, 0x7b1141c6, ped, vehicle, -1)
    call('leave-everyone', TaskEveryoneLeaveVehicle, vehicle)
    call('leave-everyone.hash', hash, 0xc1971f30, vehicle)
    call('set.wrapped', hash, 0x07500c79, { __data = ped }, { __data = vehicle }, nil, Citizen.ResultAsInteger())
    print('VEHICLE-ACCESS|' .. phase .. '.complete')
end

CreateThread(function() run('missing', 0, 0) end)
RegisterNetEvent('vehicle_access:probe', function(ped_id, vehicle_id)
    local ped = NetworkGetEntityFromNetworkId(ped_id)
    local vehicle = NetworkGetEntityFromNetworkId(vehicle_id)
    assert(ped ~= 0 and vehicle ~= 0, 'missing vehicle access probe entity')
    SetEntityOrphanMode(vehicle, 2)
    record('owned.invalid-other', SetPedIntoVehicle, ped, 0, 0)
    record('owned.invalid-other.hash', Citizen.InvokeNative, 0x7b1141c6, ped, 0x7fffffff, 0)
    run('owned', ped, vehicle)
end)
