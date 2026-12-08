local setters = {
    { "SetPedArmour", 0x4E3A0CC4, { 175 }, { -7 } },
    { "SetPedCanRagdoll", 0xCF1384C4, { true }, { 2 } },
    { "SetPedConfigFlag", 0x9CFBE10D, { 42, true }, { 43, 256 } },
    { "SetPedResetFlag", 0xCFF6FF66, { 55, false }, { 56, -1 } },
}

local function record(case, fn, ...)
    local result = table.pack(fn(...))
    local fields = { "PED-PROTECTION", case, tostring(result.n) }
    for index = 1, result.n do
        local value = result[index]
        fields[#fields + 1] = type(value) .. "=" .. tostring(value)
    end
    print(table.concat(fields, "|"))
end

local function run_ped_protection(phase, ped)
    for _, case in ipairs(setters) do
        local name, hash, named, raw = table.unpack(case)
        record(phase .. ".named." .. name, _G[name], ped, table.unpack(named))
        record(phase .. ".hash." .. name, Citizen.InvokeNative, hash, ped, table.unpack(raw))
    end
    record(phase .. ".table", SetPedConfigFlag, { __data = ped }, -33, 257, {})
    record(phase .. ".integer", Citizen.InvokeNative, 0x4E3A0CC4, ped, Citizen.ResultAsInteger())
end

CreateThread(function()
    run_ped_protection("missing", 0)
    print("PED-PROTECTION|missing.complete")
end)

RegisterNetEvent("ped_protection:probe", function(object_id)
    local ped = NetworkGetEntityFromNetworkId(object_id)
    if ped == 0 then
        print("PED-PROTECTION|owned.no-ped")
        return
    end
    run_ped_protection("owned", ped)
    print("PED-PROTECTION|owned.complete")
end)
