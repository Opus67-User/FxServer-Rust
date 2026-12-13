local dispatch, registrations, core, nativeHandlers = ...
local decode, encode, unpack = json.decode, json.encode, table.unpack
local owner = GetCurrentResourceName()
local nativeInvoker = Citizen.InvokeNative
local resultMarkers = {
    integer = Citizen.ResultAsInteger(),
    long = Citizen.ResultAsLong(),
    float = Citizen.ResultAsFloat(),
    string = Citizen.ResultAsString(),
    vector = Citizen.ResultAsVector(),
    object = Citizen.ResultAsObject2(function() end),
}
local vectorOptions = {vectorarray = true}
local playerNatives = {
    GetNumResourceMetadata = GetNumResourceMetadata,
    GetResourceMetadata = GetResourceMetadata,
    GetPlayerFromStateBagName = GetPlayerFromStateBagName,
    GetEntityFromStateBagName = GetEntityFromStateBagName,
    NetworkGetEntityOwner = NetworkGetEntityOwner,
    GetPlayers = GetPlayers,
    GetPlayerName = GetPlayerName,
    GetPlayerPed = GetPlayerPed,
    GetNumPlayerIdentifiers = GetNumPlayerIdentifiers,
    GetPlayerIdentifier = GetPlayerIdentifier,
    GetPlayerIdentifierByType = GetPlayerIdentifierByType,
    DoesPlayerExist = DoesPlayerExist,
    DropPlayer = DropPlayer,
    GetEntityHeading = GetEntityHeading,
    GetEntityHealth = GetEntityHealth,
    GetPedArmour = GetPedArmour,
    GetResourceState = GetResourceState,
}
local tracked, departing, stopped = {}, nil, false
local databaseMethods = {
    query = true, single = true, scalar = true, insert = true, update = true,
    prepare = true, rawExecute = true, transaction = true,
}
local function rememberPed(entry)
    local ped = GetPlayerPed(entry.id)
    if ped == 0 or not DoesEntityExist(ped) then return end
    local pos = GetEntityCoords(ped)
    entry.snapshot = {
        position = {pos.x, pos.y, pos.z},
        GetEntityHeading = GetEntityHeading(ped),
        GetEntityHealth = GetEntityHealth(ped),
        GetPedArmour = GetPedArmour(ped)
    }
end
local function reply(ok, value)
    if not ok then return encode({error = tostring(value)}) end
    local encoded, result = pcall(encode, {value = value}, vectorOptions)
    if encoded then return result end
    return encode({error = tostring(result)})
end

local function nativeCall(key, mode, count, args)
    if type(args) ~= "table" or math.type(count) ~= "integer" or count < 0 or count > 32 then
        error("Invalid Node native arguments")
    end
    local handler = nativeHandlers[key]
    if type(key) == "string" and handler then
        return handler(unpack(args, 1, count))
    end
    if type(key) == "number" and handler then
        if mode ~= nil then
            local marker = resultMarkers[mode]
            if not marker then error("Invalid Node native result override") end
            count = count + 1
            args[count] = marker
        end
        return nativeInvoker(key, unpack(args, 1, count))
    end
    error("Unsupported Node native: " .. tostring(key))
end

local function request(input)
    local args = decode(input)
    local op, key, value = args[1], args[2], args[3]
    if op == "export" then
        return reply(pcall(function()
            local resource = exports[key]
            return resource[value](resource, unpack(args[5], 1, args[4]))
        end))
    elseif op == "databaseCallback" then
        return reply(pcall(function()
            if not databaseMethods[key] then error("Unsupported OxMySQL callback export") end
            local resource = exports.oxmysql
            resource[key](resource, args[4], args[5], function(result, reason)
                CreateThread(function()
                    if not stopped then
                        dispatch(encode({{database = value}, result, reason}), request)
                    end
                end)
            end, owner, true)
        end))
    elseif op == "native" then
        return reply(pcall(nativeCall, key, value, args[4], args[5]))
    elseif op == "globalGet" then
        return reply(pcall(function() return GlobalState[key] end))
    elseif op == "globalSet" then
        return reply(pcall(function() GlobalState:set(key, value, args[4]) end))
    elseif owner == "ox_lib" and op == "library" then
        if key == "file" then
            return encode(LoadResourceFile(owner, value))
        elseif key == "state" then
            local cookie = AddStateBagChangeHandler(value, args[4], function(...)
                dispatch(encode({{state = args[5]}, {...}}), request)
            end)
            return encode(cookie)
        elseif key == "remove" then
            RemoveStateBagChangeHandler(value)
        elseif key == "native" then
            local result = playerNatives[value](unpack(args, 4))
            if result ~= nil then return encode(result) end
        end
    elseif owner == "ox_core" and op == "ox" then
        if key == "file" then
            return encode(LoadResourceFile(owner, value))
        elseif key == "global" then
            GlobalState[value] = args[4]
        elseif key == "set" then
            if args[5] then SetConvarReplicated(value, args[4]) else SetConvar(value, args[4]) end
        elseif key == "principal" then
            return encode(not not IsPrincipalAceAllowed(value, args[4]))
        elseif key == "native" then
            if departing and departing.snapshot and departing.handle == args[4] and departing.snapshot[value] then
                return encode(departing.snapshot[value])
            end
            local result = playerNatives[value](unpack(args, 4))
            if value == "GetPlayerPed" then
                local id = tostring(args[4])
                tracked[id] = {id = id, handle = result}
                pcall(rememberPed, tracked[id])
            end
            if result ~= nil then return encode(result) end
        elseif key == "position" then
            if departing and departing.snapshot and departing.handle == value then
                return encode(departing.snapshot.position)
            end
            local pos = GetEntityCoords(value)
            return encode({pos.x, pos.y, pos.z})
        elseif key == "inventory" then
            local inventory = exports.ox_inventory
            if value == "setPlayerInventory" then
                CreateThread(function() inventory:setPlayerInventory(args[4]) end)
            else
                local result = inventory[value](inventory, unpack(args, 4))
                if result ~= nil then return encode(result) end
            end
        elseif key == "library" then
            local resource = exports.ox_lib
            local result = resource[value](resource, unpack(args, 4))
            if result ~= nil then return encode(result) end
        end
    elseif op == "muted" then
        return encode(not not MumbleIsPlayerMuted(key))
    elseif op == "mute" then
        MumbleSetPlayerMuted(key, value)
    elseif op == "set" then
        if args[5] ~= nil then
            Player(key).state:set(value, args[4], args[5])
        else
            Player(key).state[value] = args[4]
        end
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
local startup = decode(registrations or dispatch("", request))
if core then
    CreateThread(function()
        while true do
            Wait(250)
            for _, entry in pairs(tracked) do pcall(rememberPed, entry) end
        end
    end)
    AddEventHandler("playerDropped", function(reason)
        local id = tostring(source)
        departing, tracked[id] = tracked[id], nil
        local ok, err = pcall(dispatch, encode({0, source, reason}), request)
        departing = nil
        if not ok then error(err) end
    end)
end
for index, command in ipairs(startup.commands) do
    RegisterCommand(command[1], function(source, args, raw)
        dispatch(encode({index, source, args, raw}), request)
    end, command[2])
end
local pending = {}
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
