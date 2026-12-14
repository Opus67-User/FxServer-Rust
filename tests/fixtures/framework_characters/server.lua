local readers = {
    es_extended = function(id, licenses)
        local player = exports.es_extended:getSharedObject().GetPlayerFromId(id)
        assert(tonumber(player.source) == id and player.spawned)
        local identifier = player.getIdentifier()
        local suffix = identifier:match('([^:]+)$')
        assert(licenses['license:' .. suffix] or licenses['license2:' .. suffix])
        return identifier
    end,
    ['qb-core'] = function(id, licenses)
        local data = exports['qb-core']:GetCoreObject().Functions.GetPlayer(id).PlayerData
        assert(tonumber(data.source) == id and licenses[data.license])
        return data.citizenid
    end,
    qbx_core = function(id, licenses)
        local data = exports.qbx_core:GetPlayer(id).PlayerData
        assert(tonumber(data.source) == id and licenses[data.license])
        return data.citizenid
    end
}

local function audit(reader, first, second, inventory)
    assert(first and second and first ~= second)
    local seen, characters = {}, {}
    for _, id in ipairs({first, second}) do
        assert(id > 0 and DoesPlayerExist(id))
        local licenses = {}
        for _, identifier in ipairs(GetPlayerIdentifiers(id)) do
            local hash = identifier:match('^license2?:(%x+)$')
            if hash and #hash == 40 then
                assert(not seen[hash])
                licenses[identifier] = true
            end
        end
        assert(next(licenses))
        for identifier in pairs(licenses) do seen[identifier:match(':(%x+)$')] = true end
        local character = reader(id, licenses)
        assert(type(character) == 'string' and character ~= '' and not characters[character])
        characters[character] = true
        if inventory then
            local bag = exports.ox_inventory:GetInventory(id)
            assert(tonumber(bag.id) == id and bag.owner == character and bag.type == 'player')
        end
    end
end

RegisterCommand('audit_characters', function(source, args)
    if source ~= 0 or GetInvokingResource() then return end
    local reader = readers[args[1]]
    if not reader or #args < 3 or #args > 4 or (args[4] and args[4] ~= 'ox_inventory') then
        return print('Usage: audit_characters <es_extended|qb-core|qbx_core> <id> <id> [ox_inventory]')
    end
    local ok = pcall(audit, reader, math.tointeger(args[2]), math.tointeger(args[3]), args[4])
    print(('CHARACTERS|%s|%s|%s'):format(args[1], args[4] or 'core', ok and 'pass' or 'fail'))
end, true)
