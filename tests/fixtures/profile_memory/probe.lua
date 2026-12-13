CreateThread(function()
    while not ProfilerIsRecording() do Wait(0) end
    local samples = {}
    for index = 1, 8 do
        ProfilerEnterScope('fixture.allocate')
        samples[index] = string.rep(string.char(64 + index), 16384)
        ProfilerExitScope()
        Wait(0)
    end
    print('CHECK|bytes|' .. #table.concat(samples))
end)
