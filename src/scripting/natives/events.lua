local run_handler, register, network_names = ...
local handlers, event_key = {}, 10
local kind, iterate, metatable, unpack_args = type, pairs, getmetatable, table.unpack
local fail = error

local function add(name, handler)
    local entries = handlers[name]
    if not entries then
        entries = {}
        handlers[name] = entries
    end
    event_key = event_key + 1
    entries[event_key] = handler
    register(name)
    return {name = name, key = event_key}
end

local function remove(handle)
    if not handle or not handle.key or not handle.name then
        fail("Invalid event data passed to RemoveEventHandler()", 2)
    end
    handlers[handle.name][handle.key] = nil
end

local function net(name, handler)
    if kind(name) ~= "string" then
        fail("event name must be a string", 2)
    end
    network_names[name] = true
    if handler then
        return add(name, handler)
    end
end

local function deliver(name, args, count)
    local entries = handlers[name]
    if not entries then return end
    if not args then args = {} end
    if kind(args) ~= "table" then return end
    for _, handler in iterate(entries) do
        local mt = metatable(handler)
        local callable = mt and mt.__call or handler
        if kind(callable) == "function" then
            run_handler(function()
                handler(unpack_args(args, 1, count))
            end)
        end
    end
end

local function resolve_export(owner, name)
    local result
    deliver('__cfx_export_' .. owner .. '_' .. name, {function(callback)
        if kind(callback) == 'function' then result = callback end
    end}, 1)
    return result
end

return add, remove, deliver, net, resolve_export
