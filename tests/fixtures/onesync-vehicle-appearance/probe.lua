local raw = Citizen.InvokeNative
local integer, float, string_result = Citizen.ResultAsInteger(), Citizen.ResultAsFloat(), Citizen.ResultAsString()
local function display(...)
    local values = table.pack(...)
    local items = {}
    for index = 1, values.n do
        local value = values[index]
        items[index] = type(value) .. ':' .. tostring(value)
    end
    return table.concat(items, '|')
end
for _, probe in ipairs({
    {'primary-custom', GetIsVehiclePrimaryColourCustom, 0xD7EC8760, integer},
    {'secondary-custom', GetIsVehicleSecondaryColourCustom, 0x288AD228, integer},
    {'dirt', GetVehicleDirtLevel, 0xFD15C065, float},
    {'horn', GetVehicleHornType, 0xDEA49773, integer},
    {'livery', GetVehicleLivery, 0xEC82A51D, integer},
    {'roof-livery', GetVehicleRoofLivery, 0x0872CF42, integer},
    {'plate', GetVehicleNumberPlateText, 0xE8522D58, string_result},
    {'plate-index', GetVehicleNumberPlateTextIndex, 0x499747B6, integer},
    {'wheel', GetVehicleWheelType, 0xDA58D7AE, integer},
    {'tint', GetVehicleWindowTint, 0x13D53892, integer},
}) do
    print(('APPEARANCE-PROBE|%s|%s|%s'):format(probe[1], display(probe[2](0)), display(raw(probe[3], 0, probe[4]))))
end
for _, probe in ipairs({
    {'paint', GetVehicleColours, 0x40D82D88, 2},
    {'extra', GetVehicleExtraColours, 0x80E4659B, 2},
    {'primary-rgb', GetVehicleCustomPrimaryColour, 0x1C2B9FEF, 3},
    {'secondary-rgb', GetVehicleCustomSecondaryColour, 0x3FF247A2, 3},
    {'dash', GetVehicleDashboardColour, 0xA0DBD08D, 1},
    {'interior', GetVehicleInteriorColour, 0xCCFF3B6E, 1},
    {'smoke', GetVehicleTyreSmokeColor, 0x75280015, 3},
}) do
    local pointers = {}
    for index = 1, probe[4] do pointers[index] = Citizen.PointerValueIntInitialized(index + 10) end
    print(('APPEARANCE-PROBE|%s|%s|%s'):format(probe[1], display(probe[2](0)), display(raw(probe[3], 0, table.unpack(pointers)))))
end
print('APPEARANCE-PROBE|done')
