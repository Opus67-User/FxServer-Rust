local pendingNames = {}

AddEventHandler("playerConnecting", function(name, setKickReason, deferrals)
    pendingNames[tostring(source)] = name
    print(("ADMISSION|%s|%s|%s|%s"):format(name, type(source),
        tostring(source >= 65536), tostring(GetPlayerName(source) == name)))
    if name == "Denied" then
        setKickReason("Fixture refused this connection.")
        CancelEvent()
    elseif name == "RepeatedDenied" then
        deferrals.defer()
        deferrals.done("Repeated fixture refusal.")
        deferrals.done()
    elseif name == "DefaultDenied" then
        CancelEvent()
    elseif name == "Handover" then
        deferrals.handover({fixture = {mode = "lan", ok = true}})
    elseif name == "Deferred" or name == "DeferredDenied" or name == "Combined" then
        deferrals.defer()
        Wait(120)
        deferrals.update("Checking admission")
        Wait(120)
        if name == "DeferredDenied" then
            deferrals.done("Deferred fixture refusal.")
        else
            deferrals.handover({fixture = {mode = "deferred", ok = true}})
            deferrals.done()
        end
    elseif name == "Abandoned" then
        deferrals.defer()
        Wait(3000)
        deferrals.done()
    elseif name ~= "Immediate" then
        deferrals.defer()
        Wait(100)
        deferrals.update("Checking local client")
        Wait(100)
        deferrals.done()
    end
end)

AddEventHandler("playerJoining", function(oldID)
    local previous = pendingNames[oldID]
    pendingNames[oldID] = nil
    print(("ADMISSION-JOIN|%s|%s|%s|%s|%s"):format(type(source), type(oldID),
        tostring(tonumber(oldID) ~= source), tostring(previous ~= nil),
        tostring(previous ~= nil and previous == GetPlayerName(source))))
end)
