local function record(case, result, resource)
    print(("RESOURCE-CONTROL|%s|%s|%s|%s"):format(case, type(result), tostring(result), GetResourceState(resource)))
end

local target = "resource_target"
local dependency = "resource_dependency"
local abort = true
AddEventHandler("onResourceStarting", function(resource)
    if resource == target and abort then
        abort = false
        CancelEvent()
    end
end)
AddEventHandler("onResourceStart", function(resource)
    if resource == target or resource == dependency or resource == "resource_nested" then
        print("RESOURCE-CONTROL|start-event|" .. resource)
    end
end)
AddEventHandler("onResourceStop", function(resource)
    if resource == target or resource == dependency or resource == "resource_nested" then
        print("RESOURCE-CONTROL|stop-event|" .. resource)
    end
end)

local exercise = function()
    record("missing-start", StartResource("not_installed"), "not_installed")
    record("missing-stop", StopResource("not_installed"), "not_installed")
    record("self-stop", StopResource(GetCurrentResourceName()), GetCurrentResourceName())
    record("managed-start", StartResource("baseevents"), "baseevents")
    record("managed-stop", StopResource("baseevents"), "baseevents")
    record("cancelled-start", StartResource(target), target)
    record("named-start", StartResource(target .. "\0ignored"), target)
    record("started-again", StartResource(target), target)
    record("hash-stop", Citizen.InvokeNative(0x21783161, target), target)
    record("stopped-again", StopResource(target), target)
    record("hash-start", Citizen.InvokeNative(0x29b440dc, target), target)
    record("dependency-stop", StopResource(dependency), target)
    Citizen.CreateThread(function() StartResource() end)
    Citizen.CreateThread(function() Citizen.InvokeNative(0x21783161) end)
    Citizen.CreateThread(function() print("RESOURCE-CONTROL|done") end)
end
Citizen.CreateThread(exercise)
