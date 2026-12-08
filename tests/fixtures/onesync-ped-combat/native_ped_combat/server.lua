local function record(case, fn, ...)
    local result = table.pack(fn(...))
    local fields = { 'PED-COMBAT', case, tostring(result.n) }
    for index = 1, result.n do
        fields[#fields + 1] = type(result[index]) .. '=' .. tostring(result[index])
    end
    print(table.concat(fields, '|'))
end

local function run(phase, ped, target, vehicle, target_player)
    local call = function(label, fn, ...) record(phase .. '.' .. label, fn, ...) end
    local hash = Citizen.InvokeNative
    call('combat', TaskCombatPed, ped, target, -1, 16)
    call('combat.hash', hash, 0xcb0d8932, { __data = ped }, target_player, 12, 0, Citizen.ResultAsInteger())
    call('drive', TaskDriveBy, ped, target, vehicle, 10.25, -20.5, 37.75, 12.5, -8, 258, 'fixturePattern')
    call('drive.hash', hash, 0x2b84d1c4, ped, target, { __data = vehicle }, -2.0, 3.25, 4.5, 21.75, 5, -1, 0x81234567)
    call('flee', TaskReactAndFleePed, ped, target)
    call('flee.hash', hash, 0x8a632bd8, ped, target_player, Citizen.ResultAsInteger())
    call('shoot-coord', TaskShootAtCoord, ped, 5.25, -6.5, 7.75, 500, 'fixturePattern')
    call('shoot-coord.hash', hash, 0x601c22e3, ped, 8.5, 9.25, -10.0, -1, 0x81234567)
    call('shoot-coord.omitted', TaskShootAtCoord, ped, 1.0, 2.0, 3.0)
    call('shoot-entity', TaskShootAtEntity, ped, target, 700, 'fixturePattern')
    call('shoot-entity.hash', hash, 0xac0631c9, ped, target_player, -1, 0x81234567, Citizen.ResultAsInteger())
    print('PED-COMBAT|' .. phase .. '.complete')
end

CreateThread(function() run('missing', 0, 0, 0, 0) end)
RegisterNetEvent('ped_combat:probe', function(ped_id, target_id, vehicle_id)
    local target_player = tonumber(source)
    local ped = NetworkGetEntityFromNetworkId(ped_id)
    local target = NetworkGetEntityFromNetworkId(target_id)
    local vehicle = NetworkGetEntityFromNetworkId(vehicle_id)
    assert(ped ~= 0 and target ~= 0 and vehicle ~= 0, 'missing combat probe entity')
    record('owned.invalid-drive-ped', TaskDriveBy, ped, 0, vehicle, 0.0, 0.0, 0.0, 0.0, 0, false, 0)
    record('owned.invalid-drive-vehicle', TaskDriveBy, ped, target, 0, 0.0, 0.0, 0.0, 0.0, 0, false, 0)
    record('owned.invalid-flee', TaskReactAndFleePed, ped, 0x7fffffff)
    run('owned', ped, target, vehicle, target_player)
end)
