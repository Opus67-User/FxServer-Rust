local start, heading, pitch, yaw

RegisterNetEvent('fogProbe:move', function(x, y, z, facing)
    local ped = PlayerPedId()
    if not start then
        start = GetEntityCoords(ped)
        heading = GetEntityHeading(ped)
        pitch = GetGameplayCamRelativePitch()
        yaw = GetGameplayCamRelativeHeading()
    end
    FreezeEntityPosition(ped, true)
    SetEntityCoordsNoOffset(ped, x, y, z, false, false, false)
    if facing then
        SetEntityHeading(ped, facing)
        SetGameplayCamRelativeHeading(0.0)
        SetGameplayCamRelativePitch(0.0, 1.0)
    end
end)

RegisterNetEvent('fogProbe:check', function(stage, other, object)
    local present, streamed = 0, 0
    print(('FOG|%s|camera=%s'):format(stage, GetFinalRenderedCamCoord()))
    for i = 1, 10 do
        local peer = GetPlayerFromServerId(other)
        if peer ~= -1 and NetworkIsPlayerActive(peer) and DoesEntityExist(GetPlayerPed(peer)) then
            present = present + 1
        end
        if NetworkDoesEntityExistWithNetworkId(object) then streamed = streamed + 1 end
        Wait(100)
    end
    print(('FOG|%s|ped=%d|object=%d'):format(stage, present, streamed))
    TriggerServerEvent('fogProbe:result', stage, present, streamed)
end)

local function restore()
    if not start then return end
    local ped = PlayerPedId()
    SetEntityCoordsNoOffset(ped, start.x, start.y, start.z, false, false, false)
    SetEntityHeading(ped, heading)
    SetGameplayCamRelativeHeading(yaw)
    SetGameplayCamRelativePitch(pitch, 1.0)
    FreezeEntityPosition(ped, false)
    start = nil
end

RegisterNetEvent('fogProbe:restore', restore)
AddEventHandler('onClientResourceStop', function(name)
    if name == GetCurrentResourceName() then restore() end
end)
