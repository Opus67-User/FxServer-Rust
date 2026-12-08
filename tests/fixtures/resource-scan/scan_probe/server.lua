local marker = "RESOURCE-SCAN|"
local root = GetResourcePath(GetCurrentResourceName()) .. "/cases"
local function record(case_name, result)
    local hello = result.resources.hello
    local legacy = result.resources.legacy
    local path = hello and hello.path:gsub("\\", "/")
    local author = hello and hello.metadata.author[1]
    local diagnostic = result.messages[1]
    print(("%s%s|%s|%s|%s|%s|%s|%s|%s|%s|%s"):format(marker, case_name,
        tostring(result.newResources), tostring(result.updatedResources), tostring(result.reloadedResources),
        tostring(path and path:sub(-11) == "cases/hello"), tostring(author),
        tostring(legacy and legacy.metadata.author[1]), tostring(#result.messages),
        tostring(diagnostic and diagnostic.identifier), tostring(diagnostic and diagnostic.type)))
end

local function await_callbacks(count, completed)
    while completed() < count do
        Wait(15)
    end
end

Citizen.CreateThread(function()
    local calls = 0
    local function completed() return calls end
    local returned = ScanResourceRoot(root, function(result)
        record("named", result)
        calls = calls + 1
    end)
    print(marker .. "named-return|" .. tostring(returned))
    await_callbacks(1, completed)
    local reference = Citizen.GetFunctionReference(function(result)
        record("hash", result)
        calls = calls + 1
    end)
    returned = Citizen.InvokeNative(0x636f097f, root, reference)
    print(marker .. "hash-return|" .. tostring(returned))
    await_callbacks(2, completed)
    ScanResourceRoot(root .. "/missing", function(result)
        print(marker .. "missing|" .. result.newResources .. "|" .. #result.messages)
        calls = calls + 1
    end)
    await_callbacks(3, completed)
    ScanResourceRoot(root .. "/../../..", function(result)
        print(marker .. "outside|" .. result.newResources .. "|" .. result.messages[1].identifier)
        calls = calls + 1
    end)
    await_callbacks(4, completed)
    Citizen.CreateThread(function() ScanResourceRoot(nil, function() end) end)
    Citizen.CreateThread(function() Citizen.InvokeNative(0x636f097f, root) end)
    Citizen.CreateThread(function() print(marker .. "done") end)
end)
