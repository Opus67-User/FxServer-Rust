local eventHandlers, node_handlers = ...
local error, tonumber = error, tonumber
local msgpack_pack_args = msgpack.pack_args

local ignoreNetEvent = {
    ['__cfx_internal:commandFallback'] = true
}
local eventKey = 10

function AddEventHandler(eventName, eventRoutine)
    local tableEntry = eventHandlers[eventName]

    if not tableEntry then
        tableEntry = {}

        eventHandlers[eventName] = tableEntry
    end

    if not tableEntry.handlers then
        tableEntry.handlers = {}
    end

    eventKey = eventKey + 1
    tableEntry.handlers[eventKey] = eventRoutine

    RegisterResourceAsEventHandler(eventName)

    return {
        key = eventKey,
        name = eventName
    }
end

function RemoveEventHandler(eventData)
    if not eventData or not eventData.key or not eventData.name then
        error('Invalid event data passed to RemoveEventHandler()', 2)
    end

    eventHandlers[eventData.name].handlers[eventData.key] = nil

end





function RegisterNetEvent(eventName, cb)
    if not ignoreNetEvent[eventName] then
        local tableEntry = eventHandlers[eventName]

        if not tableEntry then
            tableEntry = {}

            eventHandlers[eventName] = tableEntry
        end

        tableEntry.safeForNet = true
    end

    if cb then
        return AddEventHandler(eventName, cb)
    end
end

function TriggerEvent(eventName, ...)
    local payload = msgpack_pack_args(...)

    return TriggerEventInternal(eventName, payload, #payload)


end


function TriggerClientEvent(eventName, playerId, ...)
    local payload = msgpack_pack_args(...)

    return TriggerClientEventInternal(eventName, playerId, payload, #payload)
end

function TriggerLatentClientEvent(eventName, playerId, bps, ...)
    local payload = msgpack_pack_args(...)

    return TriggerLatentClientEventInternal(eventName, playerId, payload, #payload, tonumber(bps))
end

RegisterServerEvent = RegisterNetEvent

local addEventHandler = AddEventHandler
return function(eventName, handler)
    local handle = addEventHandler(eventName, handler)
    node_handlers[handle.key] = true
    return handle
end
