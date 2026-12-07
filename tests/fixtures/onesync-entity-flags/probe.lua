local integer, string_result = Citizen.ResultAsInteger(), Citizen.ResultAsString()
local raw = Citizen.InvokeNative
for _, probe in ipairs({
    {'visible', IsEntityVisible, 0x120B4ED5},
    {'collision-disabled', GetEntityCollisionDisabled, 0xE8C0C629},
    {'frozen', IsEntityPositionFrozen, 0xEDBE6ADD},
    {'engine', GetIsVehicleEngineRunning, 0x7DC6D022},
    {'starting', IsVehicleEngineStarting, 0xBB340D04},
    {'handbrake', GetVehicleHandbrake, 0x483B013C},
    {'radio', GetVehicleRadioStationIndex, 0x57037960},
}) do
    print(('FLAGS-PROBE|%s|%s|%s'):format(probe[1], tostring(probe[2](0)), tostring(raw(probe[3], 0, integer))))
end
print(('FLAGS-PROBE|script|%s|%s'):format(tostring(GetEntityScript(0)), tostring(raw(0xB7F70784, 0, string_result))))
print('FLAGS-PROBE|done')
