local get = GetEntityRemoteSyncedScenesAllowed
local set = SetEntityRemoteSyncedScenesAllowed

local function getHash(entity)
    return Citizen.InvokeNative(0x91b38fb6, entity)
end

local function setHash(entity, value)
    return Citizen.InvokeNative(0xd3fc9d88, entity, value)
end

local function result(method, ...)
    local values = table.pack(method(...))
    local value = values[1]
    return ('%d:%s:%s'):format(values.n, math.type(value) or type(value), tostring(value))
end

local function report(stage, fields)
    local row = 'REMOTE-SCENE|' .. stage .. '|' .. table.concat(fields, '|')
    print(row)
    return row
end

local function callback(sender, data, fields)
    TriggerClientEvent('remote_scene:callback', tonumber(sender), data.sceneId,
        report('event-' .. data.sceneId, fields))
end

AddEventHandler('requestNetworkSyncedSceneEvent', function(sender, data)
    callback(sender, data, {'request', tostring(type(sender) == 'string')})
end)

AddEventHandler('startNetworkSyncedSceneEvent', function(sender, data)
    local ped = data.pedEntities[1]
    local car = data.nonPedEntities[1]
    if data.sceneId == 45 then
        CancelEvent()
    end
    callback(sender, data, {
        'start', tostring(type(sender) == 'string'), tostring(data.isActive), tostring(data.startTime),
        tostring(data.hasAttachEntity), tostring(data.attachEntityBone), tostring(data.animDictHash),
        ('%.3f'):format(data.phaseToStopScene), ('%.3f'):format(data.rate),
        tostring(#data.pedEntities), tostring(#data.nonPedEntities), tostring(#data.mapEntities),
        tostring(ped.animPartialHash), tostring(car.animHash), tostring(ped.objectId == data.attachEntityId)
    })
end)

AddEventHandler('updateNetworkSyncedSceneEvent', function(sender, data)
    callback(sender, data, {'update', ('%.3f'):format(data.rate)})
end)

AddEventHandler('stopNetworkSyncedSceneEvent', function(sender, data)
    callback(sender, data, {'stop'})
end)

RegisterNetEvent('remote_scene:config', function(stage, pedId, carId)
    local fields = {}
    if stage == 'zero' then
        fields = { result(get, 0), result(getHash, 0), result(set, 0, true), result(setHash, 0, true) }
    else
        local ped = NetworkGetEntityFromNetworkId(pedId)
        local car = NetworkGetEntityFromNetworkId(carId)
        assert(ped ~= 0 and car ~= 0)
        fields = {result(get, ped), result(getHash, car)}
        if stage == 'allow-ped' then
            fields[3] = result(set, ped, true)
        elseif stage == 'allow-car' then
            fields[3] = result(setHash, car, 2)
        elseif stage == 'deny-ped' then
            fields[3] = result(setHash, ped, 256)
        elseif stage == 'deny-car' then
            fields[3] = result(set, car)
        end
        fields[#fields + 1] = result(getHash, ped)
        fields[#fields + 1] = result(get, car)
    end
    TriggerClientEvent('remote_scene:receipt', tonumber(source), stage, report(stage, fields))
end)
