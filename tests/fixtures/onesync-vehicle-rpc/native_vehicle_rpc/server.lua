local cases = {
    { "SetVehicleAlarm", 0x24877D84, true },
    { "SetVehicleBodyHealth", 0x920C2517, 725.5 },
    { "SetVehicleColourCombination", 0xA557AEAD, 7 },
    { "SetVehicleColours", 0x57F24253, 12, 34 },
    { "SetVehicleCustomPrimaryColour", 0x8DF9F9BC, 18, 52, 86 },
    { "SetVehicleCustomSecondaryColour", 0x9D77259E, 101, 67, 33 },
    { "SetVehicleDirtLevel", 0x2B39128B, 8.5 },
    { "SetVehicleDoorBroken", 0x8147FEA7, 2, false },
    { "SetVehicleDoorsLocked", 0x4CDD35D0, 3 },
    { "SetVehicleNumberPlateText", 0x400F9556, "FX38781\0ignored" },
}

local function record(case, fn, ...)
    local result = table.pack(fn(...))
    local fields = { "VEHICLE-RPC", case, tostring(result.n) }
    for index = 1, result.n do
        fields[#fields + 1] = type(result[index]) .. "=" .. tostring(result[index])
    end
    print(table.concat(fields, "|"))
end

local function run_cases(phase, vehicle)
    for _, case in ipairs(cases) do
        local name, hash = case[1], case[2]
        record(phase .. ".named." .. name, _G[name], vehicle, table.unpack(case, 3))
        record(phase .. ".hash." .. name, Citizen.InvokeNative, hash, vehicle, table.unpack(case, 3))
    end
    if vehicle == 0 then
        record(phase .. ".plate.missing", SetVehicleNumberPlateText, vehicle)
    end
    record(phase .. ".plate.numeric", SetVehicleNumberPlateText, vehicle, 125)
    record(phase .. ".plate.metamethod", SetVehicleNumberPlateText, vehicle, setmetatable({}, {
        __tostring = function() return "METAMETH" end,
    }))
    record(phase .. ".plate.raw.table", Citizen.InvokeNative, 0x400F9556, vehicle, { __data = "TABLE" })
end

CreateThread(function()
    run_cases("missing", 0)
    print("VEHICLE-RPC|missing.complete")
end)

RegisterNetEvent("vehicle_rpc:probe", function()
    local vehicle = CreateVehicle('blista', 0.0, 0.0, 75.0, 0.0, true, true)
    if vehicle == 0 then
        print("VEHICLE-RPC|pending.no-vehicle")
        return
    end
    run_cases("pending", vehicle)
    print("VEHICLE-RPC|pending.complete")
end)
