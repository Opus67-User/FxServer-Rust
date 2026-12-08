local native = 0xfe1589f9

local function describe(value, expected)
    if type(value) == 'number' and value ~= 0 and expected ~= 0 and value == expected then
        return math.type(value) .. ':target'
    end
    return (math.type(value) or type(value)) .. ':' .. tostring(value)
end

AddEventHandler('entityCreated', function(entity)
    if not IsPedAPlayer(entity) then
        SetEntityOrphanMode(entity, 2)
    end
end)

RegisterNetEvent('entity_attachment:query', function(stage, object, target)
    local entity = 0
    if object ~= 0 then
        entity = NetworkGetEntityFromNetworkId(object)
        assert(entity ~= 0, 'missing source clone at ' .. stage)
    end
    local expected = 0
    if target ~= 0 then
        expected = NetworkGetEntityFromNetworkId(target)
        assert(expected ~= 0, 'missing target clone at ' .. stage)
    end
    local named = table.pack(GetEntityAttachedTo(entity))
    local typed = table.pack(Citizen.InvokeNative(native, entity, Citizen.ResultAsInteger()))
    local implicit = table.pack(Citizen.InvokeNative(native, entity))
    local row = ('ENTITY-ATTACHMENT|%s|%d:%s|%d:%s|%d:%s'):format(
        stage, named.n, describe(named[1], expected), typed.n, describe(typed[1], expected),
        implicit.n, describe(implicit[1], expected))
    print(row)
    TriggerClientEvent('entity_attachment:receipt', source, stage, row)
    if stage == 'object-detached' then print('ENTITY-ATTACHMENT|done') end
end)

print('ENTITY-ATTACHMENT|ready')
