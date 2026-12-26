local previous, deliver = ...

return function(owner, name)
    local callback = previous(owner, name)
    if callback then return callback end
    deliver('__cfx_export_' .. owner .. '_' .. name, function(value)
        callback = value
    end)
    if callback == nil then return nil end
    return function(...) return callback(...) end
end
