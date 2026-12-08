local function writer(label)
    return function(channel, message)
        if message == "console-fixture-before" or message == "console-fixture-after" then
            print(("CONSOLE-PROBE|%s|%s|%s"):format(label, channel, message:sub(17)))
        end
    end
end

print("CONSOLE-PROBE|register|" .. tostring(RegisterConsoleListener(writer("named"))))
local reference = Citizen.GetFunctionReference(writer("hash"))
print("CONSOLE-PROBE|register-hash|" .. tostring(Citizen.InvokeNative(0x281b5448, reference)))
