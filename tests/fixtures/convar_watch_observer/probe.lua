local function record(tag, ...)
    local result = {}
    for i = 1, select('#', ...) do
        local value = select(i, ...)
        result[i] = type(value) .. '=' .. tostring(value)
    end
    print('WATCH-PARITY|' .. tag .. '|' .. table.concat(result, '|'))
end

local function observer(tag)
    return function(name, value, ...)
        if not name:lower():find('^audit_') then return end
        record(tag, name, value, select('#', ...), GetConvar(name, 'missing'), GetInvokingResource())
    end
end

record('observer-add', math.type(AddConvarChangeListener('audit_ex*+audit_literal.? audit_alt*', observer('glob'))))
record('wildcard-add', math.type(AddConvarChangeListener(nil, observer('wildcard'))))
record('observer-ready', GetConvar('audit_existing', 'missing'))
