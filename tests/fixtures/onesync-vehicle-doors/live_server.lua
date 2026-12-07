local done = false
local reports = 0
local raw = Citizen.InvokeNative
local integer = Citizen.ResultAsInteger()

RegisterNetEvent('doors_probe:report', function(id)
    if done then return end
    reports = reports + 1
    local player = tonumber(source)
    local car = NetworkGetEntityFromNetworkId(id)
    if car == 0 or NetworkGetEntityOwner(car) ~= player then return end
    local lock = GetVehicleDoorLockStatus(car)
    local locked_for_all = GetVehicleDoorsLockedForPlayer(car)
    local position = GetVehicleDoorStatus(car, 0)
    local siren = IsVehicleSirenOn(car)
    if reports % 10 == 1 then
        print(('DOORS-DETAIL|car|%s|%s|%s|%s'):format(tostring(lock), tostring(locked_for_all), tostring(position), tostring(siren)))
    end
    if lock ~= 2 or position ~= 7 or not siren then return end
    assert(raw(0x0D72CEF2, car, integer) == lock)
    assert(raw(0x1DC50247, car, integer) == locked_for_all)
    assert(raw(0x6E35C49C, car, 0, integer) == position)
    assert(raw(0x25EB5873, car, integer) == siren)
    done = true
    print(('DOORS-LIVE|car|%s|%s|%s|%s'):format(tostring(lock), tostring(locked_for_all), tostring(position), tostring(siren)))
    print('DOORS-LIVE|done')
    TriggerClientEvent('doors_probe:confirm', player)
end)
