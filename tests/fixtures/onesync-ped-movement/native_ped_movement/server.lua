local function record(case, fn, ...)
    local result = table.pack(fn(...))
    local fields = { 'PED-MOVEMENT', case, tostring(result.n) }
    for index = 1, result.n do
        fields[#fields + 1] = type(result[index]) .. '=' .. tostring(result[index])
    end
    print(table.concat(fields, '|'))
end

local function run(phase, ped, target, target_player)
    local call = function(label, fn, ...) record(phase .. '.' .. label, fn, ...) end
    local hash = Citizen.InvokeNative
    call('straight', TaskGoStraightToCoord, ped, 10.25, -20.5, 37.75, 1.5, -1, 180.25, 0.5)
    call('straight.hash', hash, 0x80a9e7a7, ped, -2.0, 3.25, 4.5, 2.0, 250, -90.0, 1.25, Citizen.ResultAsInteger())
    call('straight.omitted', TaskGoStraightToCoord, ped, 10.0, 20.0, 30.0)
    call('any', TaskGoToCoordAnyMeans, ped, 5.25, 6.5, 7.75, 1.5, target, true, -24, 50.5)
    call('any.hash', hash, 0xf91df93b, ped, 8.5, -9.25, 10.0, 2.5, { __data = target }, 258, 256, 1.25)
    call('entity', TaskGoToEntity, ped, target, 5000, 4.5, 1.75, 2.25, -1)
    call('entity.hash', hash, 0x374827c2, { __data = ped }, target_player, -1, 0.5, 3.0, 1073741824, 17)
    call('hands', TaskHandsUp, ped, 1200, target, -1, false)
    call('hands.hash', hash, 0x8dcc19c5, ped, -1, target_player, 500, -1, Citizen.ResultAsInteger())
    print('PED-MOVEMENT|' .. phase .. '.complete')
end

CreateThread(function() run('missing', 0, 0, 0) end)
RegisterNetEvent('ped_movement:probe', function(ped_id, target_id)
    local target_player = tonumber(source)
    local ped = NetworkGetEntityFromNetworkId(ped_id)
    local target = NetworkGetEntityFromNetworkId(target_id)
    assert(ped ~= 0 and target ~= 0, 'missing ped movement probe entity')
    record('owned.any.invalid', TaskGoToCoordAnyMeans, ped, 1.0, 2.0, 3.0, 1.0, 0, false, 0, 1.0)
    record('owned.entity.invalid', TaskGoToEntity, ped, 0x7fffffff, -1, 1.0, 1.0, 0.0, 0)
    record('owned.hands.zero', TaskHandsUp, ped, -1, 0, -1, false)
    record('owned.hands.minus-one', TaskHandsUp, ped, -1, -1, -1, false)
    run('owned', ped, target, target_player)
end)
