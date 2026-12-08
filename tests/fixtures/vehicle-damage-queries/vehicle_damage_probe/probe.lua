local raw = Citizen.InvokeNative
local integer = Citizen.ResultAsInteger()

local function value(results)
    return ('%d:%s:%s'):format(results.n, type(results[1]), tostring(results[1]))
end

RegisterNetEvent('vehicle_damage:query', function(stage, object)
    local vehicle = NetworkGetEntityFromNetworkId(object)
    if stage ~= 'zero' then
        assert(vehicle ~= 0, ('missing vehicle in %s'):format(stage))
        if stage == 'created' then SetEntityOrphanMode(vehicle, 2) end
    end
    local rows = {}
    local function record(label, named, hashed, typed)
        local row = ('VEHICLE-DAMAGE|%s|%s|%s|%s|%s'):format(stage, label, value(named), value(hashed), value(typed))
        print(row)
        rows[#rows + 1] = row
    end
    record('bullets', table.pack(HasVehicleBeenDamagedByBullets(vehicle)),
        table.pack(raw(0xb8af3137, vehicle)), table.pack(raw(0xb8af3137, vehicle, integer)))
    local function window(label, index)
        record(label, table.pack(IsVehicleWindowIntact(vehicle, index)),
            table.pack(raw(0xac4ef23d, vehicle, index)), table.pack(raw(0xac4ef23d, vehicle, index, integer)))
    end
    for index = -1, 8 do window(tostring(index), index) end
    window('nil', nil)
    window('true', true)
    window('float', 1.0)
    window('wrapped', 0x100000001)
    record('omitted', table.pack(IsVehicleWindowIntact(vehicle)),
        table.pack(raw(0xac4ef23d, vehicle)), table.pack(raw(0xac4ef23d, vehicle, integer)))
    TriggerClientEvent('vehicle_damage:receipt', source, stage, rows)
    if stage == 'reset' then print('VEHICLE-DAMAGE|done') end
end)

print('VEHICLE-DAMAGE|ready')
