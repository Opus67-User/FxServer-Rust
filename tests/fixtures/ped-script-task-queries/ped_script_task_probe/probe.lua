local raw = Citizen.InvokeNative
local integer = Citizen.ResultAsInteger()

local function describe(results)
    return ('%d:%s:%s'):format(results.n, type(results[1]), tostring(results[1]))
end

RegisterNetEvent('ped_script_task:query', function(stage, object)
    local entity = NetworkGetEntityFromNetworkId(object)
    if stage == 'non-ped' then
        entity = CreateVehicleServerSetter(GetHashKey('adder'), 'automobile', 0.0, 0.0, 0.0, 0.0)
    end
    if stage ~= 'zero' then
        assert(entity ~= 0, ('missing entity in %s'):format(stage))
        if stage == 'npc-created' then SetEntityOrphanMode(entity, 2) end
    end
    local rows = {}
    local function record(label, named, hashed, typed)
        local row = ('PED-SCRIPT-TASK|%s|%s|%s|%s|%s'):format(stage, label, describe(named), describe(hashed), describe(typed))
        print(row)
        rows[#rows + 1] = row
    end
    record('command', table.pack(GetPedScriptTaskCommand(entity)),
        table.pack(raw(0x084fe084, entity)), table.pack(raw(0x084fe084, entity, integer)))
    record('stage', table.pack(GetPedScriptTaskStage(entity)),
        table.pack(raw(0x44b0e5e2, entity)), table.pack(raw(0x44b0e5e2, entity, integer)))
    local function specific(label, index)
        record(label, table.pack(GetPedSpecificTaskType(entity, index)),
            table.pack(raw(0x7f4563d3, entity, index)), table.pack(raw(0x7f4563d3, entity, index, integer)))
    end
    for index = -1, 8 do specific(tostring(index), index) end
    specific('nil', nil)
    specific('true', true)
    specific('float', 1.0)
    specific('wrapped', 0x100000001)
    record('omitted', table.pack(GetPedSpecificTaskType(entity)),
        table.pack(raw(0x7f4563d3, entity)), table.pack(raw(0x7f4563d3, entity, integer)))
    TriggerClientEvent('ped_script_task:receipt', source, stage, rows)
    if stage == 'npc-cleared' then print('PED-SCRIPT-TASK|done') end
end)

print('PED-SCRIPT-TASK|ready')
