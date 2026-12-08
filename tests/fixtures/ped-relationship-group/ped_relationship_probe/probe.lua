local function describe(results)
    return ('%d:%s:%s'):format(results.n, type(results[1]), tostring(results[1]))
end

RegisterNetEvent('ped_relationship:query', function(phase, object)
    local entity = NetworkGetEntityFromNetworkId(object)
    if phase == 'non-ped' then
        entity = CreateVehicleServerSetter(GetHashKey('adder'), 'automobile', 0.0, 0.0, 0.0, 0.0)
    end
    if phase ~= 'zero' then
        assert(entity ~= 0, ('missing entity in %s'):format(phase))
        if phase == 'npc-created' then SetEntityOrphanMode(entity, 2) end
    end
    local hash = 0x354f283c
    local named = table.pack(GetPedRelationshipGroupHash(entity))
    local raw = table.pack(Citizen.InvokeNative(hash, entity))
    local typed = table.pack(Citizen.InvokeNative(hash, entity, Citizen.ResultAsInteger()))
    print(('PED-RELATIONSHIP|%s|%s|%s|%s'):format(phase, describe(named), describe(raw), describe(typed)))
    TriggerClientEvent('ped_relationship:receipt', source, phase)
    if phase == 'npc-cleared' then print('PED-RELATIONSHIP|done') end
end)

print('PED-RELATIONSHIP|ready')
