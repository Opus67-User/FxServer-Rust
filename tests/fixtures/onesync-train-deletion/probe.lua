local hash = 0x523ba3da
local known = {}
local function row(phase, ...)
    local arguments = table.pack(...)
    local fields = {"TRAIN-DELETE", phase}
    for index = 1, arguments.n do
        local value = arguments[index]
        fields[#fields + 1] = type(value) .. "=" .. tostring(value)
    end
    print(table.concat(fields, "|"))
end
local function live(id)
    return NetworkGetEntityFromNetworkId(id) ~= 0
end
row("zero", DeleteTrain(0), Citizen.InvokeNative(hash, 0), Citizen.InvokeNative(hash, 0, Citizen.ResultAsInteger()))
RegisterNetEvent("train_state:probe", function(phase, id)
    if phase == "engine" or phase == "caboose" or phase == "blank" then
        known[phase] = id
        row(phase, live(id))
    elseif phase == "delete_caboose" then
        row(phase, DeleteTrain(NetworkGetEntityFromNetworkId(id)))
    elseif phase == "delete_blank" then
        row(phase, Citizen.InvokeNative(hash, NetworkGetEntityFromNetworkId(id)))
    elseif phase == "after_caboose" or phase == "after_blank" then
        row(phase, live(known.engine), live(known.caboose), live(known.blank))
    end
    TriggerClientEvent("train_state:recorded", source, phase)
    if phase == "after_blank" then print("TRAIN-DELETE|done") end
end)
print("TRAIN-DELETE|ready")
