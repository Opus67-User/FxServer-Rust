local queries = {
    {'stealth', GetPedStealthMovement, 0x40321b83},
    {'strafing', IsPedStrafing, 0xefeed13c},
    {'action', IsPedUsingActionMode, 0x5ae7eda2},
    {'cuffed', IsPedHandcuffed, 0x25865633},
    {'ragdoll', IsPedRagdoll, 0xc833bbe1},
}

local function describe(values)
    if not values[1] then
        return (tostring(values[2]):match('Tried to access invalid entity: %-?%d+') or tostring(values[2]))
    end
    return ('%d:%s:%s'):format(values.n - 1, type(values[2]), tostring(values[2]))
end

local function call(native, ...)
    if pcall then return table.pack(pcall(native, ...)) end
    return table.pack(true, native(...))
end

RegisterNetEvent('ped_state:query', function(stage)
    local ped = GetPlayerPed(tostring(source))
    if stage == 'invalid' then ped = 99999 end
    local rows = {}
    for _, query in ipairs(queries) do
        local named = call(query[2], ped)
        local hash = call(Citizen.InvokeNative, query[3], ped)
        local integer = call(Citizen.InvokeNative, query[3], ped, Citizen.ResultAsInteger())
        local row = ('PED-STATE|%s|%s|%s|%s|%s'):format(
            stage, query[1], describe(named), describe(hash), describe(integer))
        print(row)
        rows[#rows + 1] = row
    end
    TriggerClientEvent('ped_state:receipt', source, stage, rows)
    if stage == 'reset' then print('PED-STATE|done') end
end)

print('PED-STATE|ready')
