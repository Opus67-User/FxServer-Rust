local raw = Citizen.InvokeNative
local integer = Citizen.ResultAsInteger()
for _, probe in ipairs({
    {'lock', GetVehicleDoorLockStatus, 0x0D72CEF2},
    {'all-players', GetVehicleDoorsLockedForPlayer, 0x1DC50247},
    {'siren', IsVehicleSirenOn, 0x25EB5873},
}) do
    print(('DOORS-PROBE|%s|%s|%s'):format(probe[1], tostring(probe[2](0)), tostring(raw(probe[3], 0, integer))))
end
print(('DOORS-PROBE|position|%s|%s|%s'):format(
    tostring(GetVehicleDoorStatus(0, 0)), tostring(GetVehicleDoorStatus(0)),
    tostring(raw(0x6E35C49C, 0, 0, integer))))
local function display(...)
    local values = table.pack(...)
    local items = {}
    for index = 1, values.n do
        local value = values[index]
        items[index] = type(value) .. ':' .. tostring(value)
    end
    return table.concat(items, '|')
end
local pointer = Citizen.PointerValueInt
local initialized = Citizen.PointerValueIntInitialized
print('DOORS-PROBE|lights-named|' .. display(GetVehicleLightsState(0)))
print('DOORS-PROBE|lights-pointers|' .. display(raw(0x7C278621, 0, pointer(), pointer(), Citizen.ReturnResultAnyway())))
print('DOORS-PROBE|lights-initialized|' .. display(raw(0x7C278621, 0, initialized(12), initialized(34), integer)))
print('DOORS-PROBE|lights-bare|' .. display(raw(0x7C278621, 0)))
print('DOORS-PROBE|done')
