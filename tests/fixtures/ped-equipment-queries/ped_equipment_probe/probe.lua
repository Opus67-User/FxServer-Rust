local current = 0xb0237302
local selected = 0xd240123e
local flashlight = 0x76876154

local function describe(values)
    local parts = {tostring(values.n)}
    for i = 1, values.n do
        parts[#parts + 1] = type(values[i]) .. ':' .. tostring(values[i])
    end
    return table.concat(parts, ':')
end

RegisterNetEvent('ped_equipment:query', function(stage)
    local ped = GetPlayerPed(tostring(source))
    local rows = {}
    local function record(label, ...)
        local row = ('PED-EQUIPMENT|%s|%s|%s'):format(stage, label, describe(table.pack(...)))
        print(row)
        rows[#rows + 1] = row
    end
    record('current-named', GetCurrentPedWeapon(ped))
    record('selected-named', GetSelectedPedWeapon(ped))
    record('flashlight-named', IsFlashLightOn(ped))
    record('current-hash', Citizen.InvokeNative(current, ped))
    record('selected-hash', Citizen.InvokeNative(selected, ped, Citizen.ResultAsInteger()))
    record('flashlight-hash', Citizen.InvokeNative(flashlight, ped, Citizen.ResultAsInteger()))
    record('current-named-extra', GetCurrentPedWeapon(ped, Citizen.PointerValueIntInitialized(180), true))
    record('current-hash-nil', Citizen.InvokeNative(current, ped, nil, true, Citizen.ResultAsInteger()))
    record('current-hash-pointer', Citizen.InvokeNative(current, ped, Citizen.PointerValueIntInitialized(180), true))
    record('current-hash-pointer-result', Citizen.InvokeNative(current, ped, Citizen.PointerValueIntInitialized(180), true, Citizen.ResultAsInteger()))
    TriggerClientEvent('ped_equipment:receipt', source, stage, rows)
    if stage == 'reset' then print('PED-EQUIPMENT|done') end
end)

print('PED-EQUIPMENT|ready')
