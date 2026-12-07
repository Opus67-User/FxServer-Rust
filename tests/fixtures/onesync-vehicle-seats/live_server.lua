local stage = 1
local integer = Citizen.ResultAsInteger()
local raw = Citizen.InvokeNative

RegisterNetEvent('seats_probe:report', function(next_stage, id)
    if next_stage ~= stage then return end
    local player = tonumber(source)
    local ped = GetPlayerPed(tostring(player))
    local car = NetworkGetEntityFromNetworkId(id)
    if ped == 0 or car == 0 then return end
    local current = GetVehiclePedIsIn(ped, false)
    local previous = GetVehiclePedIsIn(ped, true)
    local present = GetPedInVehicleSeat(car, -1)
    local last = GetLastPedInVehicleSeat(car, -1)
    if stage == 1 and (current ~= car or present ~= ped or last ~= ped) then return end
    if stage == 2 and (current ~= 0 or previous ~= car or present ~= 0 or last ~= ped) then return end
    if stage == 1 then
        assert(IsPedAPlayer(ped) == 1 and raw(0x404794CA, ped, integer) == 1)
        assert(IsPedAPlayer(car) == false)
    end
    assert(raw(0xAFE92319, ped, false, integer) == current)
    assert(raw(0xAFE92319, ped, true, integer) == previous)
    assert(raw(0x388FDE9A, car, -1, integer) == present)
    assert(raw(0xF7C6792D, car, -1, integer) == last)
    print(('SEATS-LIVE|%d|%s|%s|%s|%s'):format(stage, tostring(current == car),
        tostring(previous == car), tostring(present == ped), tostring(last == ped)))
    TriggerClientEvent('seats_probe:confirm', player, stage)
    stage = stage + 1
    if stage == 3 then print('SEATS-LIVE|done') end
end)
