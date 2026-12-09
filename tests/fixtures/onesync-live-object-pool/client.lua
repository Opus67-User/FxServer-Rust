local prefix = 'fxrust:objectPool:'
local model = GetHashKey('prop_roadcone02a')
local owned

local function wait_for(predicate)
    local deadline = GetGameTimer() + 12000
    repeat
        if predicate() then return true end
        Wait(25)
    until GetGameTimer() >= deadline
    return false
end

local function visible(id)
    if not NetworkDoesEntityExistWithNetworkId(id) then return false end
    local object = NetworkGetEntityFromNetworkId(id)
    return object ~= 0 and DoesEntityExist(object) and GetEntityModel(object) == model
end

RegisterNetEvent(prefix .. 'create', function(index)
    RequestModel(model)
    if not wait_for(function() return HasModelLoaded(model) end) then
        TriggerServerEvent(prefix .. 'created', 0)
        return
    end
    owned = CreateObjectNoOffset(model, 197.0 + index * 2.0, -933.77, 30.75, true, true, false)
    SetModelAsNoLongerNeeded(model)
    local id = 0
    if owned ~= 0 then
        FreezeEntityPosition(owned, true)
        wait_for(function()
            id = NetworkGetNetworkIdFromEntity(owned)
            return id > 0
        end)
        if id > 0 then SetNetworkIdCanMigrate(id, false) end
    end
    TriggerServerEvent(prefix .. 'created', id)
end)

RegisterNetEvent(prefix .. 'observe', function(stage, first, second)
    local passed = wait_for(function()
        return visible(first) == (stage == 'created') and visible(second) == (stage ~= 'both-deleted')
    end)
    TriggerServerEvent(prefix .. 'observed', stage, passed)
end)

CreateThread(function()
    while true do
        local position = GetEntityCoords(PlayerPedId())
        if NetworkIsSessionStarted() and IsScreenFadedIn() and IsPlayerControlOn(PlayerId())
            and #(position - vector3(195.17, -933.77, 30.69)) < 25.0 and #GetActivePlayers() == 2 then
            break
        end
        Wait(100)
    end
    for _ = 1, 60 do
        if owned then return end
        TriggerServerEvent(prefix .. 'ready')
        Wait(1000)
    end
end)
