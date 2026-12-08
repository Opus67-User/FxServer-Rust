local function record(case, fn, ...)
    local result = table.pack(fn(...))
    local fields = { 'ENTITY-PHYSICS', case, tostring(result.n) }
    for index = 1, result.n do
        fields[#fields + 1] = type(result[index]) .. '=' .. tostring(result[index])
    end
    print(table.concat(fields, '|'))
end

local function run(phase, ped, vehicle)
    local call = function(label, fn, ...) record(phase .. '.' .. label, fn, ...) end
    local hash = Citizen.InvokeNative
    call('force', ApplyForceToEntity, vehicle, 3, 10.25, -20.5, 37.75, -1.5, 2.25, -3.5,
        2, true, false, 258, -1, 256)
    call('force.hash', hash, 0xc1c0855a, { __data = vehicle }, -1, -2.0, 3.25, 4.5, 5.5, -6.5, 7.5,
        -3, 257, 2, 0, true, -2, Citizen.ResultAsInteger())
    call('force.omitted', ApplyForceToEntity, vehicle, 1)
    call('ragdoll', SetPedToRagdoll, ped, 100, 500, 2, true, 258, false)
    call('ragdoll.hash', hash, 0x83cb5052, { __data = ped }, -1, 1300, -3, 256, -1, 257, Citizen.ResultAsInteger())
    call('ragdoll.omitted', SetPedToRagdoll, ped)
    call('fall', SetPedToRagdollWithFall, ped, 200, 500, 1, 5.25, 6.5, -7.75, 1.5,
        2.25, 3.5, 4.75, -5.0, 6.25, 7.5)
    call('fall.hash', hash, 0xfa12e286, ped, -1, 1400, -2, -8.5, 9.25, 10.0, -11.5,
        12.25, 13.5, 14.75, 15.0, -16.25, 17.5, Citizen.ResultAsInteger())
    call('fall.omitted', SetPedToRagdollWithFall, ped, 400, 800, 0, 1.5, -2.75, 3.25)
    print('ENTITY-PHYSICS|' .. phase .. '.complete')
end

CreateThread(function() run('missing', 0, 0) end)
RegisterNetEvent('entity_physics:probe', function(ped_id, vehicle_id)
    local ped = NetworkGetEntityFromNetworkId(ped_id)
    local vehicle = NetworkGetEntityFromNetworkId(vehicle_id)
    assert(ped ~= 0 and vehicle ~= 0, 'missing entity physics probe entity')
    record('owned.force.invalid', ApplyForceToEntity, 0x7fffffff, 0)
    run('owned', ped, vehicle)
end)
