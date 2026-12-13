local function raised(ped)
    local shoulder = GetPedBoneCoords(ped, 0x9995, 0.0, 0.0, 0.0)
    local left = GetPedBoneCoords(ped, 0x49d9, 0.0, 0.0, 0.0)
    local right = GetPedBoneCoords(ped, 0xdead, 0.0, 0.0, 0.0)
    return math.min(left.z, right.z) > shoulder.z
end

RegisterNetEvent('outcome:watch', function(stage, duration, net, car)
    local limit = GetGameTimer() + duration
    local samples, hands, action, seated, leaning, equipped = 0, false, false, false, false, false
    repeat
        Wait(0)
        if NetworkDoesEntityExistWithNetworkId(net) and NetworkDoesEntityExistWithNetworkId(car) then
            local ped, vehicle = NetToPed(net), NetToVeh(car)
            if DoesEntityExist(ped) and DoesEntityExist(vehicle) then
                samples = samples + 1
                hands = hands or raised(ped)
                action = action or IsPedShooting(ped)
                seated = seated or GetPedInVehicleSeat(vehicle, 0) == ped
                leaning = leaning or IsPedDoingDriveby(ped)
                equipped = equipped or GetSelectedPedWeapon(ped) == GetHashKey('WEAPON_PISTOL')
            end
        end
    until GetGameTimer() >= limit
    local value
    if samples == 0 then
        value = 'missing'
    elseif stage == 'baseline' or stage == 'hands' or stage == 'lowered' then
        value = hands and 'raised' or 'down'
    elseif stage == 'passenger' then
        value = seated and 'seated' or 'absent'
    else
        value = (equipped and 'equipped' or 'unequipped') .. (action and ',fired' or ',idle')
        if stage == 'drive' then
            value = value .. (seated and ',seated' or ',absent') .. (leaning and ',leaning' or ',still')
        end
    end
    TriggerServerEvent('outcome:result', stage, value)
end)

CreateThread(function()
    while not NetworkIsSessionStarted() or PlayerPedId() == 0 do Wait(100) end
    Wait(6500)
    TriggerServerEvent('outcome:ready', GetGameBuildNumber())
end)
