local first, latest, previous
exports("beginBatch", function()
    previous = latest
    first, latest = nil, nil
    return previous ~= nil
end)

exports("save", function(callback)
    first = first or callback
    latest = callback
end)

exports("invoke", function(which)
    local callback = ({first = first, latest = latest, previous = previous})[which]
    return callback()
end)

CreateThread(function()
    Wait(250)
    local peer = exports.lifetime_js
    local restarted = peer:beginBatch()
    for i = 0, 512 do
        peer:save(function() return i end)
        if i >= 511 then
            local targets = {"first", "latest"}
            if restarted and i == 512 then targets[3] = "previous" end
            for _, which in ipairs(targets) do
                local ok, value = pcall(function() return peer:invoke(which) end)
                print(("lifetime|lua|%d|%s|%s|%s"):format(i, which, ok, tostring(value)))
            end
        end
    end
end)
