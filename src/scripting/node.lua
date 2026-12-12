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
local pending, stopped = {}, false
local new, await = promise.new, Citizen.Await
local function reference(value)
    return type(value) == "function" or type(value) == "table" and value.__cfx_functionReference ~= nil
end
local transactions = {}
local function submit(name, args)
    local response = decode(dispatch(encode({name, args}), request))
    if response.error then error(response.error) end
    return response
end
local function waitFor(ticket)
    local result = new()
    pending[ticket] = result
    return await(result)
end
local function runTransaction(ticket)
    local callback = transactions[ticket]
    transactions[ticket] = nil
    Citizen.CreateThreadNow(function()
        local ok, value = pcall(callback, function(sql, parameters)
            local response = submit("transactionQuery", {id = ticket, query = sql, parameters = parameters})
            return waitFor(response.ticket)
        end)
        if not stopped then
            submit("finishTransaction", {id = ticket, commit = ok and value ~= false})
        end
    end)
end
local function databaseRequest(name, query, parameters, callback, _, returnErrors)
    if name == "startTransaction" then
        if not reference(query) then error("Expected transaction callback") end
        local response = submit(name, {caller = GetInvokingResource() or owner})
        transactions[response.ticket] = query
        return waitFor(response.ticket)
    end
    if reference(parameters) then
        callback, parameters = parameters, nil
    end
    local args = {query = query, parameters = parameters, caller = GetInvokingResource() or owner}
    local response = submit(name, args)
    if not response.ticket then return response.value end
    if name == "awaitConnection" or name:match("_async$") or name:match("Sync$") then
        return waitFor(response.ticket)
    end
    if reference(callback) then
        pending[response.ticket] = function(value, err)
            if err and not returnErrors then
                print("OxMySQL callback query failed")
                return
            end
            Citizen.CreateThreadNow(function()
                if stopped then
                    pcall(callback, nil, err)
                elseif err then
                    callback(nil, err)
                else
                    callback(value)
                end
            end)
        end
    end
end
for _, name in ipairs(startup.exports) do
    exports(name, function(...)
        if stopped then error("Node resource stopped") end
        if startup.database then return databaseRequest(name, ...) end
        local response = decode(dispatch(encode({name, {...}}), request))
        if response.error then error(response.error) end
        if response.ticket then
            return waitFor(response.ticket)
        end
        return response.value
    end)
end
for index, event in ipairs(startup.events) do
    RegisterNetEvent(event, function(...)
        dispatch(encode({-index, source or 0, {...}}), request)
    end)
end
local function finish(ticket, value, err)
    transactions[ticket] = nil
    local result = pending[ticket]
    pending[ticket] = nil
    if type(result) == "function" then
        result(value, err)
    elseif result then
        if err then result:reject(err) else result:resolve(value) end
    elseif err then
        print("Unobserved Node database request failed")
    end
end
local function settle(input)
    if not input then
        stopped = true
        for ticket in pairs(pending) do
            finish(ticket, nil, "Node resource stopped")
        end
        return
    end
    for _, entry in ipairs(decode(input)) do
        if entry.opened then
            runTransaction(entry.ticket)
        else
            finish(entry.ticket, entry.value, entry.error)
        end
    end
end
return request, settle
