RegisterCommand("console_fixture_emit", function(_, args)
    local phase = args[1]
    local payload = "console-fixture-" .. phase
    print(payload, 42, true)
    local expected = payload .. "\t42\ttrue\n"
    local named = GetConsoleBuffer()
    local raw = Citizen.InvokeNative(0xe57429fa, Citizen.ResultAsString())
    print(("CONSOLE-PROBE|buffer|%s|%s|%s"):format(phase,
        tostring(named:find(expected, 1, true) ~= nil),
        tostring(raw == named)))
end, false)
print("CONSOLE-PROBE|ready")
