local run_handler, register = ...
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

local function deliver(name, args)
    local entries = handlers[name]
    if not entries then return end
    if not args then args = {} end
    if kind(args) ~= "table" then return end
    for _, handler in iterate(entries) do
        local mt = metatable(handler)
        local callable = mt and mt.__call or handler
        if kind(callable) == "function" then
            run_handler(function()
                handler(unpack_args(args))
            end)
        end
    end
end

return add, remove, deliver
