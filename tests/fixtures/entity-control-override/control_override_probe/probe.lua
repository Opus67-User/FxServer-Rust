local set = SetEntityIgnoreRequestControlFilter
local hash = 0x9f7f8d36

local function value(method, ...)
    local values = table.pack(method(...))
    local first = values[1]
    return ('%d:%s:%s'):format(values.n, math.type(first) or type(first), tostring(first))
end

local function ready(stage, result)
    local row = 'CONTROL-OVERRIDE|lua-' .. stage .. '|' .. result
    print(row)
    TriggerClientEvent('control_override:receipt', tonumber(source), row)
end

RegisterNetEvent('control_override:config', function(stage, object)
    local entity = NetworkGetEntityFromNetworkId(object)
    assert(stage == 'zero' or entity ~= 0)
    local result
    if stage == 'zero' then
        result = value(set, 0, true) .. '|' .. value(Citizen.InvokeNative, hash, 0, true)
    elseif stage == 'filter-all' then
        SetConvar('sv_filterRequestControl', '4')
    elseif stage == 'filter-player' then
        SetConvar('sv_filterRequestControl', '2')
    elseif stage == 'filter-off' then
        SetConvar('sv_filterRequestControl', '0')
    elseif stage == 'filter-settled' then
        SetConvar('sv_filterRequestControlSettleTimer', '0')
        SetConvar('sv_filterRequestControl', '3')
    elseif stage == 'allow-named' then
        result = value(set, entity, true)
    elseif stage == 'allow-hash' then
        result = value(Citizen.InvokeNative, hash, entity, 2, Citizen.ResultAsInteger())
    elseif stage == 'omitted-hash' then
        result = value(Citizen.InvokeNative, hash, entity)
    elseif stage == 'omitted-named' then
        result = value(set, entity)
    elseif stage == 'clear-nil' then
        result = value(Citizen.InvokeNative, hash, entity, nil)
    elseif stage == 'clear-byte' then
        result = value(set, entity, 256)
    elseif stage == 'strict' then
        SetRoutingBucketEntityLockdownMode(0, 'strict')
    elseif stage == 'inactive' then
        SetRoutingBucketEntityLockdownMode(0, 'inactive')
    elseif stage == 'move-bucket' then
        SetPlayerRoutingBucket(tonumber(source), 5)
    elseif stage == 'reset-bucket' then
        SetPlayerRoutingBucket(tonumber(source), 0)
    end
    ready(stage, result or 'set')
end)
