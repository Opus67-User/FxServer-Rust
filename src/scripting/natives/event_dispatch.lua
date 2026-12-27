local run_handler, eventHandlers, node_handlers = ...
local type, pairs, getmetatable, unpack = type, pairs, getmetatable, table.unpack

return function(eventName, data, count, payload)
    local entry = eventHandlers[eventName]
    local handlers = entry and entry.handlers
    if not handlers then return end
    if not data then data = {} end
    if type(data) ~= 'table' then return end

    local table_unpack = unpack
    if count then
        table_unpack = function(values) return unpack(values, 1, count) end
    end

    for key, handler in pairs(handlers) do
        local mt = getmetatable(handler)
        local callable = mt and mt.__call or handler

        if type(callable) == 'function' then
            if node_handlers[key] then
                run_handler(function()
                    handler(payload, table_unpack(data))
                end)
            else




                run_handler(function()
                    handler(table_unpack(data))
                end)
            end
        end
    end
end
