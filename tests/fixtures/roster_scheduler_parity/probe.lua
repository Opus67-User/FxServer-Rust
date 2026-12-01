local function record(case, ...)
    local args = table.pack(...)
    local result = {}
    for i = 1, args.n do
        result[i] = (math.type(args[i]) or type(args[i])) .. ':' .. tostring(args[i])
    end
    print(('roster-scheduler %s %d %s'):format(case, args.n, table.concat(result, '|')))
end

local canceled = SetTimeout(60000, function() error('canceled timeout ran') end)
record('cancel', math.type(canceled), ClearTimeout(canceled), ClearTimeout(canceled))
local handle = CreateThread(function()
    record('before')
    record('after-nil-wait', Wait())
    record('after-number-wait', Wait(0))
    Citizen.SetTimeout(10, function()
        record('nested-timeout')
        record('complete')
    end)
end)
record('create', math.type(handle))
