local raw = Citizen.InvokeNative
local integer = Citizen.ResultAsInteger()
local function state(label)
    print(('PROFILER|%s|%s|%s'):format(label, tostring(ProfilerIsRecording()), tostring(raw(0xF8B7D7BB, integer))))
end
state('before')
CreateThread(function()
    while not ProfilerIsRecording() do Wait(0) end
    state('during')
    ProfilerEnterScope('fixture.outer')
    raw(0xC795A4A9, 'fixture.inner')
    local sum = 0
    for index = 1, 2000 do sum = sum + index end
    raw(0xB39CA35C)
    ProfilerExitScope()
    assert(sum == 2001000)
    print('PROFILER|work|2001000')
    while ProfilerIsRecording() do Wait(0) end
    state('after')
end)
