CreateThread(function()
    while not NetworkIsSessionStarted() or PlayerPedId() == 0 do Wait(100) end
    Wait(6000)
    TriggerServerEvent('effects:ready')
end)

local marker
local function findMarker()
    local blip = GetFirstBlipInfoId(280)
    while DoesBlipExist(blip) do
        if #(GetBlipCoords(blip) - vector3(211.0, -936.0, 30.0)) < 1.0 then return blip end
        blip = GetNextBlipInfoId(280)
    end
end

RegisterNetEvent('effects:check', function(id)
    local actor = GetPlayerServerId(PlayerId()) == 1
    if actor then
        RequestNamedPtfxAsset('core')
        local stop = GetGameTimer() + 5000
        while not HasNamedPtfxAssetLoaded('core') and GetGameTimer() < stop do Wait(50) end
        if HasNamedPtfxAssetLoaded('core') then
            UseParticleFxAssetNextCall('core')
            StartNetworkedParticleFxNonLoopedAtCoord('ent_sht_water', 211.0, -936.0, 31.0, 0.0, 0.0, 0.0, 1.0, false, false, false)
            RemoveNamedPtfxAsset('core')
        end
    end
    Wait(5000)
    marker = findMarker()
    local car = NetworkDoesEntityExistWithNetworkId(id) and NetToVeh(id) or 0
    if car == 0 then TriggerServerEvent('effects:report', 'missing') return end
    local a, b = GetVehicleColours(car)
    local plate = GetVehicleNumberPlateText(car):gsub('%s+', '')
    TriggerServerEvent('effects:report', ('%d|%s|%d|%d|%s|%d|%s'):format(
        GetPedArmour(PlayerPedId()), tostring(GetPlayerInvincible(PlayerId())), a, b,
        plate, GetVehicleDoorLockStatus(car), tostring(marker ~= nil)))
end)

RegisterNetEvent('effects:removed', function()
    TriggerServerEvent('effects:finish', marker ~= nil and DoesBlipExist(marker))
end)
