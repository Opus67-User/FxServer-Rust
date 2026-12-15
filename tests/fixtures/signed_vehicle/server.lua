local first, vehicle
AddEventHandler('playerConnecting', function()
    print('LIVE|connecting|'..GetNumPlayerTokens(source))
end)
RegisterNetEvent('live:ready',function()
    local id = source
    local n = GetNumPlayerTokens(id)
    print('LIVE|ready|'..id..'|'..n..'|'..tostring(GetPlayerToken(id,0) ~= nil)..'|'..tostring(GetPlayerToken(id,n) == nil))
    if first then return end
    first = id
    local pos = GetEntityCoords(GetPlayerPed(id))
    vehicle = CreateVehicleServerSetter('blista','automobile',pos.x+6,pos.y+6,pos.z,60.0)
    print('LIVE|vehicle|'..tostring(GetEntityRotation(vehicle)))
    TriggerClientEvent('live:vehicle',id,NetworkGetNetworkIdFromEntity(vehicle))
    SetTimeout(22000,function()
        if DoesEntityExist(vehicle) then DeleteEntity(vehicle) end
    end)
end)
RegisterNetEvent('live:timeout',function()
    if source == first then print('LIVE|timeout') end
end)
RegisterNetEvent('live:changed',function(ok)
    if source ~= first then return end
    print('LIVE|changed|'..tostring(ok))
    SetTimeout(2500,function()
        if not DoesEntityExist(vehicle) then return end
        local a,b = GetVehicleColours(vehicle)
        local result,on,high = GetVehicleLightsState(vehicle)
        print(('LIVE|outputs|%s|%s|%s|%s|%s|%s|%s|%s'):format(NetworkGetEntityOwner(vehicle),a,b,GetVehicleNumberPlateText(vehicle),GetVehicleDoorLockStatus(vehicle),tostring(result),tostring(on),tostring(high)))
        DeleteEntity(vehicle)
        print('LIVE|deleted|'..tostring(not DoesEntityExist(vehicle)))
    end)
end)
