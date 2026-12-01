local raw = Citizen.InvokeNative
local string_result = Citizen.ResultAsString()
local payload = string.char(0x91, 0x83, 0xa4)..'name'..string.char(0xa6)..'origin'
    ..string.char(0xa4)..'file'..string.char(0xa9)..'source.js'
    ..string.char(0xa4)..'line'..string.char(9)

FormatStackObservation('raw-first', raw(0xd70c3bca, payload, #payload, string_result))
FormatStackObservation('raw-suppressed', raw(0xd70c3bca, payload, #payload, string_result))
local function inspect()
    local trace = raw(0xd70c3bca, nil, 0, string_result)
    return trace
end
FormatStackObservation('raw-null', inspect())
FormatStackObservation('raw-null-implicit', raw(0xd70c3bca, nil, 0))
