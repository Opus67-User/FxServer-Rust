format_stack_observations = {}

function FormatStackObservation(id, ...)
    local values = table.pack(...)
    local value = values[1]
    local bytes = type(value) == 'string' and value:gsub('.', function(byte)
        return ('%02x'):format(byte:byte())
    end) or tostring(value)
    local record = ('format-stack-parity %s %d %s %s'):format(id, values.n, type(value), bytes)
    format_stack_observations[#format_stack_observations + 1] = record
    print(record)
end

local function make_trace(frames)
    local trace = FormatStackTrace(frames)
    return trace
end
FormatStackObservation('named-first', make_trace({
    {name = 'origin', file = 'source.lua', sourcefile = 'mapped.lua', line = 23},
    {name = 'worker', file = 'helper.lua', line = -1},
}))
FormatStackObservation('named-suppressed', FormatStackTrace(nil))
FormatStackObservation('named-map-suppressed', FormatStackTrace({name = 'map'}))
FormatStackObservation('null-after-suppressed', Citizen.InvokeNative(0xd70c3bca, nil, 0, Citizen.ResultAsString()))
