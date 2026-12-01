local weapon = GetHashKey('WEAPON_PISTOL')
local asset = 'core'

RequestNamedPtfxAsset(asset)

RegisterNetEvent('rustPistol:render', function(shooter, x, y, z)
    if source ~= 65535 then
        return
    end
    CreateThread(function()
        local started = GetGameTimer()
        while not HasNamedPtfxAssetLoaded(asset) do
            if GetGameTimer() - started > 1000 then
                return
            end
            Wait(0)
        end
        UseParticleFxAssetNextCall(asset)
        if StartParticleFxNonLoopedAtCoord('bul_concrete', x, y, z, 0.0, 0.0, 0.0, 0.8, false, false, false) then
            TriggerEvent('rustPistol:rendered', shooter, x, y, z)
        end
    end)
end)

CreateThread(function()
    local lastPed, lastAmmo, equipped, shot, spent
    while true do
        local ped = PlayerPedId()
        local now = GetGameTimer()
        local inVehicle = IsPedInAnyVehicle(ped, false)
        if ped ~= lastPed or inVehicle then
            lastAmmo, equipped, shot, spent = nil, nil, nil, nil
        end
        if not inVehicle and GetSelectedPedWeapon(ped) == weapon then
            equipped = now
        end
        if equipped and now - equipped <= 100 then
            local ammo = GetAmmoInPedWeapon(ped, weapon)
            if IsPedShooting(ped) then
                shot = now
            end
            if lastAmmo and ammo == lastAmmo - 1 then
                spent = now
            end
            if spent and now - spent > 100 then
                spent = nil
            end
            if spent and shot and math.abs(spent - shot) <= 100 then
                local hit, point = GetPedLastWeaponImpactCoord(ped)
                if hit then
                    TriggerServerEvent('rustPistol:impact', point.x, point.y, point.z)
                    spent = nil
                end
            end
            lastAmmo = ammo
        else
            lastAmmo, equipped, shot, spent = nil, nil, nil, nil
        end
        lastPed = ped
        Wait(0)
    end
end)
