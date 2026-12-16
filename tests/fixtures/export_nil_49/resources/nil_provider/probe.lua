exports('triple', function()
    return 1, nil, nil
end)

exports('reverse', function()
    local function observe(...)
        local first, second, third = ...
        print(('export-nil provider<-driver count=%d positions=%s|%s|%s'):format(
            select('#', ...), tostring(first), tostring(second), tostring(third)))
    end
    observe(exports.nil_driver:triple())
end)
