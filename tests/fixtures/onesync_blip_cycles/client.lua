local function countMarkers()
    local count, seen = 0, {}
    local handle = GetFirstBlipInfoId(280)
    while DoesBlipExist(handle) and not seen[handle] do
        seen[handle] = true
        if #(GetBlipCoords(handle) - vector3(211.0, -936.0, 30.0)) < 0.5 then count = count + 1 end
        handle = GetNextBlipInfoId(280)
    end
    return count
end

local function rgb(r, g, b)
    return ('%d,%d,%d'):format(r, g, b)
end

RegisterNetEvent('cycles:inspect', function(phase, net, actor)
    Wait(phase == 'created' and 5000 or 2200)
    local ped = PlayerPedId()
    local car = NetworkDoesEntityExistWithNetworkId(net) and NetToVeh(net) or 0
    if car == 0 then TriggerServerEvent('cycles:report', phase, 'missing') return end
    local hasMarker = DoesBlipExist(GetBlipFromEntity(car))
    local fields = {countMarkers(), hasMarker and 1 or 0}
    if phase == 'created' then
        fields[#fields+1] = rgb(GetVehicleCustomPrimaryColour(car))
        fields[#fields+1] = rgb(GetVehicleCustomSecondaryColour(car))
        fields[#fields+1] = ('%.0f'):format(GetVehicleBodyHealth(car))
        fields[#fields+1] = ('%.0f'):format(GetVehicleDirtLevel(car))
        if GetPlayerServerId(PlayerId()) == actor then
            fields[#fields+1] = math.abs(GetEntityHeading(ped) - 125.0) < 1 and 1 or 0
        end
    end
    if GetPlayerServerId(PlayerId()) == actor then
        fields[#fields+1] = GetPedArmour(ped)
        fields[#fields+1] = IsPlayerControlOn(PlayerId()) and 1 or 0
        fields[#fields+1] = GetPedConfigFlag(ped, 184, true) and 1 or 0
        fields[#fields+1] = GetScriptTaskStatus(ped, GetHashKey('SCRIPT_TASK_HANDS_UP'))
    end
    TriggerServerEvent('cycles:report', phase, table.concat(fields, '|'))
end)

CreateThread(function()
    while not NetworkIsSessionStarted() or PlayerPedId() == 0 do Wait(100) end
    Wait(6000)
    TriggerServerEvent('cycles:ready')
end)
