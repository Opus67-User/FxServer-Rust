local done = false
local reports = 0
local reports_by_player = {}
local raw = Citizen.InvokeNative
local integer, float = Citizen.ResultAsInteger(), Citizen.ResultAsFloat()
local pointer = Citizen.PointerValueInt

local function inspect(player, id)
    if done then return end
    local car = NetworkGetEntityFromNetworkId(id)
    if car == 0 or NetworkGetEntityOwner(car) ~= player then return end
    reports = reports + 1
    local owned = HasVehicleBeenOwnedByPlayer(car)
    local repairs = GetVehicleTotalRepairs(car)
    local steer = GetVehicleSteeringAngle(car)
    local r, g, b = GetVehicleNeonColour(car)
    if reports % 20 == 1 then
        print(('DETAIL-STATE|%s|%d|%.4f|%d|%d|%d'):format(tostring(owned), repairs, steer, r, g, b))
    end
    if owned ~= 1 or repairs ~= 1 or math.abs(steer - 14.9126) > 0.0001 or r ~= 151 or g ~= 5 or b ~= 37 then return end
    local rr, rg, rb = raw(0xD9319DCB, car, pointer(), pointer(), pointer())
    assert(r == rr and g == rg and b == rb)
    assert(raw(0xE4E83A5B, car, integer) == owned)
    assert(raw(0x9963D5F9, car, integer) == repairs)
    assert(raw(0x1382FCEA, car, float) == steer)
    done = true
    if GetVehicleNeonEnabled then
        print(('DETAIL-NEON-ENABLED|%s|%s|%s|%s'):format(tostring(GetVehicleNeonEnabled(car, 0)),
            tostring(GetVehicleNeonEnabled(car, 1)), tostring(GetVehicleNeonEnabled(car, 2)), tostring(GetVehicleNeonEnabled(car, 3))))
    end
    print(('DETAIL-LIVE|car|%s|%d|%.4f|%d|%d|%d'):format(tostring(owned), repairs, steer, r, g, b))
    print('DETAIL-LIVE|done')
    TriggerClientEvent('detail_probe:confirm', player)
end

RegisterNetEvent('detail_probe:report', function(id)
    if done then return end
    local player = tonumber(source)
    reports_by_player[player] = id
    inspect(player, id)
end)

CreateThread(function()
    while not done do
        for player, id in pairs(reports_by_player) do inspect(player, id) end
        Wait(0)
    end
end)
