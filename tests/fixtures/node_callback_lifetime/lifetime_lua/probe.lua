local first, latest
exports("save", function(callback)
    first = first or callback
    latest = callback
end)

exports("invoke", function(which)
    local callback = which == "first" and first or latest
    return callback()
end)

CreateThread(function()
    Wait(250)
    local peer = exports.lifetime_js
    for i = 0, 512 do
        peer:save(function() return i end)
        if i >= 511 then
            for _, which in ipairs({"first", "latest"}) do
                local ok, value = pcall(function() return peer:invoke(which) end)
                print(("lifetime|lua|%d|%s|%s|%s"):format(i, which, ok, tostring(value)))
            end
        end
    end
end)
