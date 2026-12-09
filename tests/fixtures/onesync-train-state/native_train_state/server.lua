local cases = {
    { "GetTrainBackwardCarriage", 0x0456E34A, true },
    { "GetTrainCarriageEngine", 0x095070FA, true },
    { "GetTrainCarriageIndex", 0x4B8285CF },
    { "GetTrainCruiseSpeed", 0xA4921EF5 },
    { "GetTrainDirection", 0x8DAF79B6 },
    { "GetTrainForwardCarriage", 0x24DC88D9, true },
    { "GetTrainState", 0x81B50033 },
    { "GetTrainTrackIndex", 0x09AA339D },
    { "IsTrainCaboose", 0xFA9336E5 },
    { "DoesTrainStopAtStations", 0x77CC80DC },
}

local function record(case, link, fn, ...)
    local result = table.pack(fn(...))
    local fields = { "TRAIN-STATE", case, tostring(result.n) }
    for index = 1, result.n do
        local value = result[index]
        if link and type(value) == "number" and value ~= 0 then
            value = NetworkGetNetworkIdFromEntity(value)
        end
        fields[#fields + 1] = type(value) .. "=" .. tostring(value)
    end
    print(table.concat(fields, "|"))
end

local function run(phase, train)
    for _, case in ipairs(cases) do
        local name, hash, link = table.unpack(case)
        record(phase .. ".named." .. name, link, _G[name], train)
        record(phase .. ".hash." .. name, link, Citizen.InvokeNative, hash, train)
    end
    print("TRAIN-STATE|" .. phase .. ".complete")
end

CreateThread(function()
    run("missing", 0)
end)

RegisterNetEvent("train_state:probe", function(phase, object_id)
    local train = NetworkGetEntityFromNetworkId(object_id)
    if train == 0 then
        print("TRAIN-STATE|" .. phase .. ".no-entity")
        return
    end
    run(phase, train)
    TriggerClientEvent("train_state:recorded", source, phase)
end)
