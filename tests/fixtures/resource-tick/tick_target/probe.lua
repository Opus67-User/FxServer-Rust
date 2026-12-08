RegisterNetEvent("tick_probe:queue")
AddEventHandler("tick_probe:queue", function()
    SetTimeout(0, function() SetConvar("tick_target_state", "done") end)
end)
