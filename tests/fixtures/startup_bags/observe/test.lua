local function log(label,value)
    print("CHECK|"..label.."|"..tostring(value))
end
GlobalState.before = 2
log("before",GlobalState.before)
local w = AddStateBagChangeHandler("kept","global",function(bag,key,value) log("handler"..value,GlobalState.kept) end)
GlobalState.kept = 42
log("kept",GlobalState.kept)
GlobalState.other = 3
log("other",GlobalState.other)
local r = AddStateBagChangeHandler("removed","global",function() log("removed",true) end)
GlobalState.removed = 4
RemoveStateBagChangeHandler(r)
log("removednow",GlobalState.removed)
AddEventHandler("onResourceStart", function(resource)
    if resource == "observe" then log("start",GlobalState.kept) end
end)
AddEventHandler("onServerResourceStart", function(resource)
    if resource == "observe" then log("serverStart",GlobalState.kept) end
end)
CreateThread(function()
    log("first",GlobalState.kept)
    Wait(200)
    log("second",GlobalState.kept)
    log("other2",GlobalState.other)
    log("removed2",GlobalState.removed)
    GlobalState.kept = 50
    log("after",GlobalState.kept)
    print("CHECK|DONE")
end)
