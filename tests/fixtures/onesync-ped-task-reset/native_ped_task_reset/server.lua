local resets = {
    { "ClearPedTasks", 0xDE3316AB },
    { "ClearPedTasksImmediately", 0xBC045625 },
    { "ClearPedSecondaryTask", 0xA635F451 },
}

local function record(case, fn, ...)
    local result = table.pack(fn(...))
    local fields = { "PED-TASK-RESET", case, tostring(result.n) }
    for index = 1, result.n do
        local value = result[index]
        fields[#fields + 1] = type(value) .. "=" .. tostring(value)
    end
    print(table.concat(fields, "|"))
end

local function run_ped_task_resets(phase, ped)
    for _, case in ipairs(resets) do
        local name, hash = table.unpack(case)
        record(phase .. ".named." .. name, _G[name], ped)
        record(phase .. ".hash." .. name, Citizen.InvokeNative, hash, ped)
    end
    record(phase .. ".table", ClearPedTasks, { __data = ped }, {})
    record(phase .. ".integer", Citizen.InvokeNative, 0xDE3316AB, ped, Citizen.ResultAsInteger())
end

CreateThread(function()
    run_ped_task_resets("missing", 0)
    print("PED-TASK-RESET|missing.complete")
end)

RegisterNetEvent("ped_task_reset:probe", function(object_id)
    local ped = NetworkGetEntityFromNetworkId(object_id)
    if ped == 0 then
        print("PED-TASK-RESET|owned.no-ped")
        return
    end
    run_ped_task_resets("owned", ped)
    print("PED-TASK-RESET|owned.complete")
end)
