AddEventHandler('__rust_host_call', function(resource, method, arguments, count)
    if source ~= '' and source ~= 0 and source ~= nil then return end
    local function invoke()
        local target = exports[resource]
        local args = msgpack.unpack(arguments)
        return target[method](target, table.unpack(args, 1, count))
    end
    local values = table.pack(pcall(invoke))
    if values[1] then
        TriggerEvent('__rust_host_return', table.unpack(values, 2, values.n))
    end
end)
