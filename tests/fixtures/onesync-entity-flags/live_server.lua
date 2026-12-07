local done = false
local raw = Citizen.InvokeNative
local integer, string_result = Citizen.ResultAsInteger(), Citizen.ResultAsString()

RegisterNetEvent('flags_probe:report', function(id)
    if done then return end
    local player = tonumber(source)
    local car = NetworkGetEntityFromNetworkId(id)
    if car == 0 or NetworkGetEntityOwner(car) ~= player then return end
    local visible = IsEntityVisible(car)
    local frozen = IsEntityPositionFrozen(car)
    local no_collision = GetEntityCollisionDisabled(car)
    local script = GetEntityScript(car)
    if not visible or not frozen or not no_collision or script ~= 'flags_live' then return end
    local engine = GetIsVehicleEngineRunning(car)
    local starting = IsVehicleEngineStarting(car)
    local handbrake = GetVehicleHandbrake(car)
    local radio = GetVehicleRadioStationIndex(car)
    assert(raw(0x120B4ED5, car, integer) == visible)
    assert(raw(0xEDBE6ADD, car, integer) == frozen)
    assert(raw(0xE8C0C629, car, integer) == no_collision)
    assert(raw(0xB7F70784, car, string_result) == script)
    assert(raw(0x7DC6D022, car, integer) == (engine or 0))
    assert(raw(0xBB340D04, car, integer) == (starting or 0))
    assert(raw(0x483B013C, car, integer) == (handbrake or 0))
    assert(raw(0x57037960, car, integer) == radio)
    done = true
    print(('FLAGS-LIVE|entity|%s|%s|%s|%s'):format(tostring(visible), tostring(frozen), tostring(no_collision), script))
    print(('FLAGS-LIVE|vehicle|%s|%s|%s|%d'):format(tostring(engine), tostring(starting), tostring(handbrake), radio))
    print('FLAGS-LIVE|done')
    TriggerClientEvent('flags_probe:confirm', player)
end)
