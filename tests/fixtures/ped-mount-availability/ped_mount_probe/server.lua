local function record(case, fn, ...)
    if type(fn) ~= 'function' then
        print('MOUNT-AVAILABILITY|' .. case .. '|unavailable')
        return
    end
    local result = table.pack(fn(...))
    local fields = { 'MOUNT-AVAILABILITY', case, tostring(result.n) }
    for index = 1, result.n do
        fields[#fields + 1] = type(result[index]) .. '=' .. tostring(result[index])
    end
    print(table.concat(fields, '|'))
end

local function probe(phase, ped)
    record(phase .. '.mount', GetMount, ped)
    record(phase .. '.mount.hash', Citizen.InvokeNative, 0xdd31ec4e, ped, Citizen.ResultAsInteger())
    record(phase .. '.on-mount', IsPedOnMount, ped)
    record(phase .. '.on-mount.hash', Citizen.InvokeNative, 0x43103006, ped, Citizen.ReturnResultAnyway())
    print('MOUNT-AVAILABILITY|' .. phase .. '.complete')
end

CreateThread(function()
    local game = GetConvar('gamename', 'unknown')
    print('MOUNT-AVAILABILITY|mode|' .. game)
    print('MOUNT-AVAILABILITY|named|' .. type(GetMount) .. '|' .. type(IsPedOnMount))
    probe('missing', 0)
    if game == 'gta5' and type(CreatePed) == 'function' then
        local ped = CreatePed(4, GetHashKey('a_m_m_business_01'), 0.0, 0.0, 72.0, 0.0, true, true)
        if ped ~= 0 and DoesEntityExist(ped) then
            probe('live', ped)
            DeleteEntity(ped)
        end
    end
end)
