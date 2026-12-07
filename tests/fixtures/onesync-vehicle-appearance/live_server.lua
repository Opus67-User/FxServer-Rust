local done = false
local reports = 0
local raw = Citizen.InvokeNative
local integer, float, string_result = Citizen.ResultAsInteger(), Citizen.ResultAsFloat(), Citizen.ResultAsString()
local pointer = Citizen.PointerValueInt

RegisterNetEvent('appearance_probe:report', function(id)
    if done then return end
    reports = reports + 1
    local car = NetworkGetEntityFromNetworkId(id)
    if car == 0 or NetworkGetEntityOwner(car) ~= tonumber(source) then return end
    local primary, secondary = GetVehicleColours(car)
    local r, g, b = GetVehicleCustomPrimaryColour(car)
    local plate = GetVehicleNumberPlateText(car)
    local dirt = GetVehicleDirtLevel(car)
    local tint = GetVehicleWindowTint(car)
    if reports % 10 == 1 then
        print(('APPEARANCE-DETAIL|car|%s|%s|%s|%s|%s|%s|%s|%s'):format(
            tostring(primary), tostring(secondary), tostring(r), tostring(g), tostring(b),
            tostring(plate), tostring(dirt), tostring(tint)))
    end
    if r ~= 45 or g ~= 67 or b ~= 89 or not plate or not plate:match('C0D3X') or dirt ~= 5 or tint ~= 2 then return end
    local p, s = raw(0x40D82D88, car, pointer(), pointer())
    local hr, hg, hb = raw(0x1C2B9FEF, car, pointer(), pointer(), pointer())
    assert(primary == p and secondary == s and r == hr and g == hg and b == hb)
    assert(GetIsVehiclePrimaryColourCustom(car) == 1 and raw(0xD7EC8760, car, integer) == 1)
    assert(raw(0xE8522D58, car, string_result) == plate)
    assert(raw(0xFD15C065, car, float) == dirt)
    assert(raw(0x13D53892, car, integer) == tint)
    done = true
    print(('APPEARANCE-LIVE|car|%d|%d|%d|%d|%d|%s|%d|%d'):format(primary, secondary, r, g, b, plate:match('%S+'), dirt, tint))
    print('APPEARANCE-LIVE|done')
    TriggerClientEvent('appearance_probe:confirm', source)
end)
