local run_handler, register, network_names = ...
local node_handlers = {}
local handlers, event_key = {}, 10
local kind, iterate, metatable, unpack_args = type, pairs, getmetatable, table.unpack
local fail = error
local scheduler = "citizen:/scripting/lua/scheduler.lua:"

local function entry(name)
    local found = handlers[name]
    if not found then
        found = {}
        handlers[name] = found
    end
    return found
end

local function add(name, handler)
    if name == nil then fail(scheduler .. "261: table index is nil", 0) end
    local found = entry(name)
    if not found.handlers then found.handlers = {} end
    event_key = event_key + 1
    found.handlers[event_key] = handler
    register(name)
    return {name = name, key = event_key}
end

local function add_node(name, handler)
    local handle = add(name, handler)
    node_handlers[handle.key] = true
    return handle
end

local function remove(handle)
    if not handle or not handle.key or not handle.name then
        fail("Invalid event data passed to RemoveEventHandler()", 2)
    end
    local entries = handlers[handle.name].handlers
    if entries[handle.key] then node_handlers[handle.key] = nil end
    entries[handle.key] = nil
end

local function net(name, handler)
    if name == nil then fail(scheduler .. "299: table index is nil", 0) end
    if kind(name) ~= "string" then
        fail("event name must be a string", 2)
    end
    network_names[name] = true
    entry(name).safeForNet = true
    if handler then
        return add(name, handler)
    end
end

local function deliver(name, args, count, payload)
    local found = handlers[name]
    local entries = found and found.handlers
    if not entries then return end
    if not args then args = {} end
    if kind(args) ~= "table" then return end
    for key, handler in iterate(entries) do
        local mt = metatable(handler)
        local callable = mt and mt.__call or handler
        if kind(callable) == "function" then
            run_handler(function()
                if node_handlers[key] then
                    handler(payload, unpack_args(args, 1, count))
                else
                    handler(unpack_args(args, 1, count))
                end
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

return add, remove, deliver, net, resolve_export, add_node, handlers
