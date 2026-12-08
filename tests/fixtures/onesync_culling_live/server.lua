local clients = {}
local observer, creator
local observations = {}
local started, created

local function waitUntil(check, milliseconds)
    local startedAt = GetGameTimer()
    repeat
        if check() then return true end
        Wait(100)
    until GetGameTimer() - startedAt >= milliseconds
    return false
end

local stages = {
    {name = 'world-grid', position = 220.0, bucket = 0, radius = 5.0, visible = true},
    {name = 'distance-exit', position = 650.0, bucket = 0, radius = 50.0, visible = false},
    {name = 'player-override', position = 650.0, bucket = 0, radius = 0.0, playerRadius = 500.0, visible = true},
    {name = 'distance-return', position = 220.0, bucket = 0, radius = 50.0, visible = true},
    {name = 'bucket-exit', position = 220.0, bucket = 2, radius = 50.0, visible = false},
    {name = 'bucket-return', position = 220.0, bucket = 0, radius = 50.0, visible = true},
}

RegisterNetEvent('cullingProbe:ready', function()
    local player = tonumber(source)
    if started or clients[1] == player or not player then return end
    clients[#clients + 1] = player
    if #clients ~= 2 then return end
    observer, creator = math.min(table.unpack(clients)), math.max(table.unpack(clients))
    started = true
    TriggerClientEvent('cullingProbe:create', creator)
end)

RegisterNetEvent('cullingProbe:created', function(id)
    if tonumber(source) ~= creator or created then return end
    created = true
    CreateThread(function()
        local vehicle
        if not waitUntil(function()
            vehicle = NetworkGetEntityFromNetworkId(id)
            return vehicle ~= 0 and tonumber(NetworkGetEntityOwner(vehicle)) == creator
        end, 15000) then
            print('CULL|failure|vehicle')
            return
        end
        for _, stage in ipairs(stages) do
            SetEntityDistanceCullingRadius(vehicle, stage.radius)
            SetPlayerCullingRadius(tostring(observer), stage.playerRadius or 0.0)
            SetPlayerRoutingBucket(observer, stage.bucket)
            if math.abs(GetEntityCoords(vehicle).x - stage.position) >= 5 then
                TriggerClientEvent('cullingProbe:move', creator, id, stage.position)
            end
            if not waitUntil(function()
                return math.abs(GetEntityCoords(vehicle).x - stage.position) < 5
            end, 15000) then
                print('CULL|failure|vehicle-position')
                return
            end
            TriggerClientEvent('cullingProbe:observe', observer, stage.name, id, stage.visible)
            if not waitUntil(function() return observations[stage.name] ~= nil end, 30000) then
                print('CULL|failure|' .. stage.name)
                return
            end
            local playerPosition = GetEntityCoords(GetPlayerPed(tostring(observer)))
            local vehiclePosition = GetEntityCoords(vehicle)
            local vehicleOwner = tonumber(NetworkGetEntityOwner(vehicle))
            print(('CULL-DIAG|%s|%.1f|%.1f|%s'):format(
                stage.name, playerPosition.x, vehiclePosition.x, tostring(vehicleOwner)))
            if vehicleOwner ~= creator then
                print('CULL|failure|vehicle-owner')
                return
            end
            print(('CULL|%s|%s'):format(stage.name, tostring(observations[stage.name])))
        end
        DeleteEntity(vehicle)
        print('CULL|done')
    end)
end)

RegisterNetEvent('cullingProbe:observed', function(stage, visible)
    if tonumber(source) == observer and type(visible) == 'boolean' and observations[stage] == nil then
        observations[stage] = visible
    end
end)

print('CULL|ready')
print(('CULL-DIAG|settings|%s|%s|%s'):format(
    GetConvar('onesync_distanceCulling', 'true'),
    GetConvar('onesync_enableInfinity', 'false'),
    GetConvar('onesync_enableBeyond', 'false')))
