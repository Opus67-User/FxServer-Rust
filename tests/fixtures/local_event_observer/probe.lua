source = 'observer-source'

local function value(id, ...)
    local values = table.pack(...)
    local output = {}
    for index = 1, values.n do
        local entry = values[index]
        output[index] = (math.type(entry) or type(entry)) .. ':' .. tostring(entry)
    end
    print(('local-event %s %d %s'):format(id, values.n, table.concat(output, '|')))
end

AddEventHandler('local:shared', function(...)
    local a, b, text, data, hole, last = ...
    value('observer-arguments', source, select('#', ...), a, b, #text, text:byte(2),
        data.key, data[1], hole, last)
    data.key = 'modified in observer'
    value('observer-cancel', CancelEvent())
end)

AddEventHandler('local:source', function()
    value('observer-source-during', source)
end)

AddEventHandler('local:raw', function(...)
    value('observer-raw', source, select('#', ...), ...)
end)
