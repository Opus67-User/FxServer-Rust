local sku = 1

local function describe(method, ...)
    local result = table.pack(method(...))
    local value = result[1]
    return ('%d:%s:%s'):format(result.n, math.type(value) or type(value), tostring(value))
end

local function loadedHash(player)
    return Citizen.InvokeNative(0x1d14f4fe, player)
end

local function ownedHash(player, key)
    return Citizen.InvokeNative(0xdef0480b, player, key)
end

local function loadHash(player)
    return Citizen.InvokeNative(0x7995539e, player)
end

local function record(case, stage, method, ...)
    print(('EXT-COMMERCE|%s|%s|%s'):format(case, stage, describe(method, ...)))
end

local function probe(case, player)
    record(case, 'loaded-named-before', IsPlayerCommerceInfoLoadedExt, player)
    record(case, 'loaded-hash-before', loadedHash, player)
    record(case, 'owned-named-before', DoesPlayerOwnSkuExt, player, sku)
    record(case, 'owned-hash-before', ownedHash, player, sku)
    record(case, 'load-named', LoadPlayerCommerceDataExt, player)
    record(case, 'load-hash', loadHash, player)
    Wait(200)
    record(case, 'loaded-named-after', IsPlayerCommerceInfoLoadedExt, player)
    record(case, 'loaded-hash-after', loadedHash, player)
    record(case, 'owned-named-after', DoesPlayerOwnSkuExt, player, sku)
    record(case, 'owned-hash-after', ownedHash, player, sku)
    print('EXT-COMMERCE|' .. case .. '|done')
end

assert(GetConvar('sv_tebexSecret', '') == '')
CreateThread(function()
    probe('missing', '65534')
end)

RegisterCommand('probe_extended_commerce', function(player)
    if player == 0 then return end
    if GetPlayerIdentifierByType(player, 'fivem') ~= nil then
        print('EXT-COMMERCE|lan|skipped-account-present')
        return
    end
    CreateThread(function()
        probe('lan', tostring(player))
        TriggerClientEvent('extended_commerce:completed', player, true)
    end)
end, false)
