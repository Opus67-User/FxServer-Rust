local cases = {
    { "ClearPedProp", 0x2D23D743, 2 },
    { "SetPedComponentVariation", 0xD4F7B05C, 11, 18, 3, 1 },
    { "SetPedDefaultComponentVariation", 0xC866A984 },
    { "SetPedEyeColor", 0xEC09DB1B, 12 },
    { "SetPedFaceFeature", 0x6C8D4458, 3, -0.5 },
    { "SetPedHeadBlendData", 0x60746B88, 21, 22, 23, 31, 32, 33, 0.25, 0.5, 0.75, true },
    { "SetPedHeadOverlay", 0xD28DBA90, 5, 7, 0.625 },
    { "SetPedHeadOverlayColor", 0x78935A27, 5, 2, 13, 14 },
    { "SetPedPropIndex", 0x0829F2E2, 1, 16, 5, true },
    { "SetPedRandomComponentVariation", 0x4111BA46, 1 },
    { "SetPedRandomProps", 0xE3318E0E },
}

local function record(case, fn, ...)
    local result = table.pack(fn(...))
    local fields = { "PED-APPEARANCE", case, tostring(result.n) }
    for index = 1, result.n do
        fields[#fields + 1] = type(result[index]) .. "=" .. tostring(result[index])
    end
    print(table.concat(fields, "|"))
end

local function run_ped_cases(phase, ped)
    for _, case in ipairs(cases) do
        local name, hash = case[1], case[2]
        record(phase .. ".named." .. name, _G[name], ped, table.unpack(case, 3))
        record(phase .. ".hash." .. name, Citizen.InvokeNative, hash, ped, table.unpack(case, 3))
    end
    record(phase .. ".blend.word_bits", SetPedHeadBlendData, { __data = ped },
        41, 42, 43, 51, 52, 53, 0x3E800000, 0x3F000000, 0x3F400000, false)
    record(phase .. ".face.default", Citizen.InvokeNative, 0x6C8D4458, ped, 2, Citizen.ResultAsInteger())
end

CreateThread(function()
    run_ped_cases("missing", 0)
    print("PED-APPEARANCE|missing.complete")
end)

RegisterNetEvent("ped_appearance:probe", function(object_id)
    local ped = NetworkGetEntityFromNetworkId(object_id)
    if ped == 0 then
        print("PED-APPEARANCE|owned.no-ped")
        return
    end
    run_ped_cases("owned", ped)
    print("PED-APPEARANCE|owned.complete")
end)
