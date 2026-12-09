local cases = {
    { "DoesBoatSinkWhenWrecked", 0x43F15989 },
    { "IsBoatAnchoredAndFrozen", 0xD5C39EE6 },
    { "IsBoatWrecked", 0x9049DB44 },
}

local function record(case, fn, ...)
    local result = table.pack(fn(...))
    local fields = { "BOAT-CONDITION", case, tostring(result.n) }
    for index = 1, result.n do
        local value = result[index]
        fields[#fields + 1] = type(value) .. "=" .. tostring(value)
    end
    print(table.concat(fields, "|"))
end

local function run(phase, vehicle)
    for _, case in ipairs(cases) do
        local name, hash = table.unpack(case)
        record(phase .. ".named." .. name, _G[name], vehicle)
        record(phase .. ".hash." .. name, Citizen.InvokeNative, hash, vehicle)
    end
    print("BOAT-CONDITION|" .. phase .. ".complete")
end

CreateThread(function()
    run("missing", 0)
    local vehicle = CreateVehicleServerSetter(GetHashKey("blista"), "automobile", 0.0, 0.0, 1.0, 0.0)
    if vehicle ~= 0 then
        run("automobile", vehicle)
    end
end)

RegisterNetEvent("boat_condition:probe", function(phase, object_id)
    local vehicle = NetworkGetEntityFromNetworkId(object_id)
    if vehicle == 0 then
        print("BOAT-CONDITION|" .. phase .. ".no-entity")
        return
    end
    run(phase, vehicle)
    TriggerClientEvent("boat_condition:recorded", source, phase)
end)
