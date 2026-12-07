local modes = {'strict', 'relaxed', 'inactive', 'no_dummy', 'strict'}
local labels = {'strict', 'relaxed', 'inactive', 'no_dummy', 'strict-hash'}
local stages = {}

AddEventHandler('entityCreating', function(entity)
    if GetEntityType(entity) == 2 then
        print(('LOCKDOWN-DETAIL|creation|%d|%d|%d'):format(GetEntityRoutingBucket(entity),
            GetEntityPopulationType(entity), NetworkGetEntityOwner(entity)))
    end
end)

local function start(player, stage)
    if stage > #modes then
        print('LOCKDOWN-LIVE|done')
        return
    end
    stages[player] = stage
    local bucket = 4 + stage
    if stage == 2 or stage >= 4 then
        Citizen.InvokeNative(0xA0F2201F, bucket, modes[stage])
    else
        SetRoutingBucketEntityLockdownMode(bucket, modes[stage])
    end
    SetPlayerRoutingBucket(tostring(player), bucket)
    print(('LOCKDOWN-DETAIL|bucket|%s|%d'):format(modes[stage], GetPlayerRoutingBucket(tostring(player))))
    Citizen.SetTimeout(600, function()
        TriggerClientEvent('lockdown_probe:create', player, stage)
    end)
end

RegisterNetEvent('lockdown_probe:ready', function()
    local player = tonumber(source)
    if not stages[player] then start(player, 1) end
end)

RegisterNetEvent('lockdown_probe:result', function(stage, id)
    local player = tonumber(source)
    if stages[player] ~= stage then return end
    local vehicle = NetworkGetEntityFromNetworkId(id)
    local exists = vehicle ~= 0 and DoesEntityExist(vehicle) and NetworkGetEntityOwner(vehicle) == player
        and GetEntityModel(vehicle) == GetHashKey('blista') and GetEntityPopulationType(vehicle) == 7
    if exists then
        print(('LOCKDOWN-DETAIL|observed|%s|%d'):format(modes[stage], GetEntityPopulationType(vehicle)))
    end
    print(('LOCKDOWN-LIVE|%s|%s'):format(labels[stage], tostring(exists)))
    start(player, stage + 1)
end)
