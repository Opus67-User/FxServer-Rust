local reports, active = {}, ''
RegisterNetEvent('outcome:result', function(stage, result)
    if stage == active and type(result) == 'string' then reports[tonumber(source)] = result end
end)
local function state(entity)
    if not DoesEntityExist(entity) then return 'missing' end
    return ('%s:%s:%s'):format(NetworkGetEntityOwner(entity), GetEntityHealth(entity), GetEntityCoords(entity))
end
CreateThread(function()
    Wait(2000)
    local car = CreateVehicle(GetHashKey('blista'), 209.0, -938.0, 30.2, 0.0, true, true)
    Wait(3500)
    for i=1,3 do
        local actor = CreatePed(4, GetHashKey('a_m_m_business_01'), 209.0, -941.0, 30.7, 0.0, true, true)
        local other = CreatePed(4, GetHashKey('a_m_y_business_03'), 216.0, -941.0, 30.7, 180.0, true, true)
        Wait(3000)
        GiveWeaponToPed(actor, GetHashKey('WEAPON_PISTOL'), 120, false, true)
        Wait(1300)
        print(('OBS|before|%d|%s|%s'):format(i,state(actor),state(other)))
        active, reports = 'combat'..i, {}
        TaskCombatPed(actor, other, 0, 16)
        TriggerClientEvent('outcome:watch', -1, active, 5500, NetworkGetNetworkIdFromEntity(actor), NetworkGetNetworkIdFromEntity(car))
        local limit=GetGameTimer()+10000
        while not (reports[1] and reports[2]) and GetGameTimer()<limit do Wait(100) end
        print(('OBS|after|%d|%s|%s|%s|%s'):format(i,state(actor),state(other),reports[1],reports[2]))
        if DoesEntityExist(actor) then DeleteEntity(actor) end
        if DoesEntityExist(other) then DeleteEntity(other) end
        Wait(1000)
    end
    DeleteEntity(car)
    print('OBS|complete')
end)
