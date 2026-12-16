local function triple()
    return 1, nil, nil
end

exports('triple', triple)

local function observe(direction, ...)
    local first, second, third = ...
    print(('export-nil %s count=%d positions=%s|%s|%s'):format(
        direction, select('#', ...), tostring(first), tostring(second), tostring(third)))
end

observe('local', triple())
observe('driver<-provider', exports.nil_provider:triple())
exports.nil_provider:reverse()
