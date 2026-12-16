AddEventHandler("playerConnecting", function(name, _, deferrals)
    if name ~= "Combined" and name ~= "RepeatedDenied" then
        return
    end
    deferrals.defer()
    Wait(60)
    deferrals.update("Checking secondary")
    Wait(350)
    deferrals.handover({secondary = 42})
    deferrals.done()
end)
