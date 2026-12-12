local dispatch, registrations = ...
local decode, encode, unpack = json.decode, json.encode, table.unpack
local owner = GetCurrentResourceName()
local function request(input)
    local args = decode(input)
    local op, key, value = args[1], args[2], args[3]
    if op == "export" then
        local resource = exports[owner]
        local result = resource[key](resource, unpack(args, 3))
        if result == nil then return "null" end
        return encode(result)
    elseif op == "muted" then
        return encode(not not MumbleIsPlayerMuted(key))
    elseif op == "mute" then
        MumbleSetPlayerMuted(key, value)
    elseif op == "set" then
        Player(key).state[value] = args[4]
    elseif op == "get" then
        local result = Player(key).state[value]
        if result == nil then return "null" end
        return encode(result)
    elseif op == "client" then
        TriggerClientEvent(unpack(args, 2))
    elseif op == "ace" then
        return encode(not not IsPlayerAceAllowed(key, value))
    elseif op == "emit" then
        TriggerEvent(unpack(args, 2))
    else
        error("Unsupported Node request")
    end
    return "null"
end
local startup = decode(registrations)
for index, command in ipairs(startup.commands) do
    RegisterCommand(command[1], function(source, args, raw)
        dispatch(encode({index, source, args, raw}), request)
    end, command[2])
end
for _, name in ipairs(startup.exports) do
    exports(name, function(...)
        local response = decode(dispatch(encode({name, {...}}), request))
        if response.error then error(response.error) end
        return response.value
    end)
end
for index, event in ipairs(startup.events) do
    RegisterNetEvent(event, function(...)
        dispatch(encode({-index, source or 0, {...}}), request)
    end)
end
return request
