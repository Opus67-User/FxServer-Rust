local dispatch, readBag, extraNatives, encodeBody, projectCallbacks, rawPayload, rawEvent, rawListeners, leaseCallback, releasedCallbacks = ...
local decode, jsonEncode, unpack, null = json.decode, json.encode, table.unpack, json.null
local packArguments = msgpack.pack_args
local options = {pretty = false, vectorarray = true, empty_table_as_array = true}
local function encode(value)
    return jsonEncode(value, options)
end
local owner = GetCurrentResourceName()
local playerNatives = {
    GetNumResourceMetadata = GetNumResourceMetadata,
    GetResourceMetadata = GetResourceMetadata,
    GetPlayerFromStateBagName = GetPlayerFromStateBagName,
    GetEntityFromStateBagName = GetEntityFromStateBagName,
    NetworkGetEntityOwner = NetworkGetEntityOwner,
    GetPlayers = GetPlayers,
    GetPlayerName = GetPlayerName,
    GetPlayerPed = GetPlayerPed,
    GetNumPlayerTokens = GetNumPlayerTokens,
    GetPlayerToken = GetPlayerToken,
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
local natives = {}
for _, name in ipairs({
    "GetConvar", "GetConvarInt", "GetConvarBool", "GetConvarFloat", "SetConvar",
    "SetConvarReplicated", "SetConvarServerInfo", "GetCurrentResourceName", "GetInvokingResource",
    "GetNumResources", "GetResourceByFindIndex", "GetResourcePath", "GetResourceState",
    "GetResourceMetadata", "GetNumResourceMetadata", "LoadResourceFile", "SaveResourceFile",
    "StartResource", "StopResource", "GetGameName", "GetGameTimer", "GetHashKey",
    "IsDuplicityVersion", "GetNumPlayerIndices", "GetPlayerFromIndex",
    "GetPlayerName", "GetPlayerEndpoint", "GetPlayerPed", "GetPlayerPing", "GetPlayerLastMsg",
    "GetNumPlayerTokens", "GetPlayerToken",
    "GetNumPlayerIdentifiers", "GetPlayerIdentifier", "GetPlayerIdentifierByType", "DoesPlayerExist",
    "GetPlayerRoutingBucket", "SetPlayerRoutingBucket", "GetPlayerFromStateBagName", "DropPlayer",
    "GetEntityRoutingBucket", "SetEntityRoutingBucket", "GetEntityFromStateBagName", "GetEntityCoords",
    "GetEntityType", "GetEntityHeading", "GetEntityHealth", "DoesEntityExist", "GetEntityModel",
    "NetworkGetEntityOwner", "NetworkGetNetworkIdFromEntity", "NetworkGetEntityFromNetworkId",
    "EnsureEntityStateBag", "StateBagHasKey", "GetStateBagValue", "GetStateBagKeys", "IsPlayerAceAllowed", "IsPrincipalAceAllowed",
    "IsAceAllowed", "ExecuteCommand", "CancelEvent", "WasEventCanceled",
    "GetResourceKvpString", "GetResourceKvpInt", "GetResourceKvpFloat", "SetResourceKvp",
    "SetResourceKvpInt", "SetResourceKvpFloat", "SetResourceKvpFloatNoSync", "DeleteResourceKvp", "StartFindKvp",
    "FindKvp", "EndFindKvp", "SetGameType", "SetMapName", "GetRegisteredCommands",
    "SetPedHairColor", "SetPedDecoration", "ApplyPedOverlay", "N_0xce5d0e5e315db238"
}) do
    if type(_G[name]) == "function" then natives[name] = _G[name] end
end
for _, name in ipairs(extraNatives) do
    if type(_G[name]) == "function" then natives[name] = _G[name] end
end
local markers = {
    ResultAsInteger = Citizen.ResultAsInteger,
    ResultAsLong = Citizen.ResultAsLong,
    ResultAsString = Citizen.ResultAsString,
    ResultAsFloat = Citizen.ResultAsFloat,
    ResultAsObject2 = Citizen.ResultAsObject2,
    ResultAsVector = Citizen.ResultAsVector,
    ReturnResultAnyway = Citizen.ReturnResultAnyway,
    PointerValueInt = Citizen.PointerValueInt,
    PointerValueIntInitialized = Citizen.PointerValueIntInitialized,
    PointerValueFloat = Citizen.PointerValueFloat,
    PointerValueFloatInitialized = Citizen.PointerValueFloatInitialized,
    PointerValueVector = Citizen.PointerValueVector,
}
local invoke = Citizen.InvokeNative
local function invokeNative(hash, packet)
    local args = packet.values
    for _, spec in ipairs(packet.markers) do
        args[spec[1]] = markers[spec[2]](spec[3])
    end
    local results = table.pack(invoke(tonumber(hash, 16), unpack(args, 1, packet.count)))
    for i = 1, results.n do
        local value = results[i]
        if type(value) == "vector3" then results[i] = {value.x, value.y, value.z} end
        if value == nil then results[i] = null end
    end
    if results.n == 1 then return encode(results[1]) end
    results.n = nil
    return encode(results)
end
local floatArguments = {
    AddBlipForArea = {1, 2, 3, 4, 5},
    AddBlipForCoord = {1, 2, 3},
    AddBlipForRadius = {1, 2, 3, 4},
    ApplyForceToEntity = {3, 4, 5, 6, 7, 8},
    CreateColshapeCircle = {1, 2, 3},
    CreateColshapeCuboid = {1, 2, 3, 4, 5, 6},
    CreateColshapeCylinder = {1, 2, 3, 4, 5},
    CreateColshapePolygon = {1, 2},
    CreateColshapeRectangle = {1, 2, 3, 4, 5, 6},
    CreateColshapeSphere = {1, 2, 3, 4},
    CreateObject = {2, 3, 4},
    CreateObjectNoOffset = {2, 3, 4},
    CreatePed = {3, 4, 5, 6},
    CreateVehicle = {2, 3, 4, 5},
    CreateVehicleServerSetter = {3, 4, 5, 6},
    GetEntitiesInRadius = {1, 2, 3, 4},
    IsPointInsideColshape = {2, 3, 4},
    N_0xce5d0e5e315db238 = {1, 2, 3, 4, 5},
    SetEntityCoords = {2, 3, 4},
    SetEntityDistanceCullingRadius = {2},
    SetEntityHeading = {2},
    SetEntityRotation = {2, 3, 4},
    SetEntityVelocity = {2, 3, 4},
    SetPedFaceFeature = {3},
    SetPedHeadBlendData = {8, 9, 10},
    SetPedHeadOverlay = {4},
    SetPedToRagdollWithFall = {5, 6, 7, 8, 9, 10, 11, 12, 13, 14},
    SetPlayerCullingRadius = {2},
    SetVehicleBodyHealth = {2},
    SetVehicleDirtLevel = {2},
    TaskDriveBy = {4, 5, 6, 7},
    TaskEnterVehicle = {5},
    TaskGoStraightToCoord = {2, 3, 4, 5, 7, 8},
    TaskGoToCoordAnyMeans = {2, 3, 4, 5, 9},
    TaskGoToEntity = {4, 5, 6},
    TaskPlayAnim = {4, 5, 8},
    TaskPlayAnimAdvanced = {4, 5, 6, 7, 8, 9, 10, 11, 14},
    TaskShootAtCoord = {2, 3, 4},
}
local function nativeResult(...)
    local results = table.pack(...)
    if results.n < 2 then return ... end
    for i = 1, results.n do
        if results[i] == nil then results[i] = false end
    end
    results.n = nil
    return results
end
local function nativeCall(key, ...)
    local result
    if key == "GetStateBagValue" then
        local packed = readBag(...)
        if packed then return packed end
        result = GetStateBagValue(...)
    elseif key == "SetResourceKvpFloat" or key == "SetResourceKvpFloatNoSync" then
        local name, number = ...
        result = natives[key](name, (number or 0) + 0.0)
    elseif key == "GetConvarFloat" then
        local name, fallback = ...
        result = GetConvarFloat(name, (fallback or 0) + 0.0)
    else
        local floats = floatArguments[key]
        if floats then
            local args = table.pack(...)
            for _, index in ipairs(floats) do
                if math.type(args[index]) == "integer" then args[index] = args[index] + 0.0 end
            end
            result = nativeResult(natives[key](unpack(args, 1, args.n)))
        else
            result = nativeResult(natives[key](...))
        end
    end
    if result == nil then return "null" end
    if type(result) == "vector3" then return encode({result.x, result.y, result.z}) end
    return encode(result)
end
local tracked, departing = {}, nil
local function rememberPed(entry)
    local ped = GetPlayerPed(entry.id)
    if ped == 0 or not DoesEntityExist(ped) then return end
    local pos = GetEntityCoords(ped)
    entry.handle = ped
    entry.snapshot = {
        position = {pos.x, pos.y, pos.z},
        GetEntityHeading = GetEntityHeading(ped),
        GetEntityHealth = GetEntityHealth(ped),
        GetPedArmour = GetPedArmour(ped)
    }
end
local request, addCommand, addExport, waitFor
local maxCallbacks = 16384
local callbacks, nextCallback, oldestCallback, liveCallbacks = {}, 0, 1, 0
local function forget(id)
    if callbacks[id] == nil then return end
    callbacks[id] = nil
    liveCallbacks = liveCallbacks - 1
end
local function remember(fn)
    nextCallback = nextCallback + 1
    callbacks[nextCallback] = fn
    liveCallbacks = liveCallbacks + 1
    while liveCallbacks > maxCallbacks do
        forget(oldestCallback)
        oldestCallback = oldestCallback + 1
    end
    return nextCallback
end
local function callable(value)
    if type(value) == "function" then return value ~= null end
    if type(value) ~= "table" or not rawget(value, "__cfx_functionReference") then return false end
    local meta = getmetatable(value)
    return type(meta) == "table" and type(rawget(meta, "__call")) == "function"
end
local function arguments(event, ...)
    local values, methods = {}
    for i = 1, select("#", ...) do
        local value = select(i, ...)
        if event == "playerConnecting" and i == 3 and type(value) == "table" then
            methods = {}
            for name, fn in pairs(value) do
                if callable(fn) then methods[name] = remember(fn) end
            end
            value = nil
        end
        if value == nil then value = null end
        values[i] = value
    end
    local projected, refs = projectCallbacks(values, null)
    for _, pair in ipairs(refs) do pair[2] = remember(pair[2]) end
    if methods then refs[#refs + 1] = {3, methods} end
    return projected, refs
end
local function encodeResult(ticket, value)
    local values, refs = arguments(nil, value)
    if ticket then return encode({{returned = ticket, ok = true}, values, refs}) end
    return encode({values = values, refs = refs})
end
local function exportError(resource, name, message)
    message = tostring(message)
    local reason = message:match("\n%^5 An error occurred while calling export .-:\n  (.*)\n%^5 %-%-%-$") or message
    reason = reason:gsub("^citizen:/scripting/lua/scheduler%.lua:%d+: ", ""):gsub("\n  ", "\n")
    if reason == "nil" then
        reason = ("An error occurred while calling export %s of resource %s - see above for details"):format(name, resource)
    end
    return reason
end
local pending, stopped = {}, false
local nextExport, waitingExports = 0, 0
local new, await = promise.new, Citizen.Await
function waitFor(ticket)
    local result = new()
    pending[ticket] = result
    return await(result)
end
local function flushReleased()
    local ids = releasedCallbacks()
    if ids then dispatch(encode({{release = ids}}), request) end
end
local incoming
local function exportResult(reply)
    if reply.error then error(reply.error) end
    if reply.ticket then return waitFor(reply.ticket) end
    if reply.packet then return (incoming(reply.packet)) end
    return reply.value
end
function incoming(packet)
    local values = packet.values
    for _, pair in ipairs(packet.callbacks) do
        local path, id = pair[1], pair[2]
        local parent = values
        for i = 1, #path - 1 do parent = parent[path[i]] end
        local lease = leaseCallback(id)
        parent[path[#path]] = function(...)
            local data, refs = arguments(nil, ...)
            return exportResult(decode(dispatch(encode({{callback = lease()}, data, refs}), request)))
        end
    end
    flushReleased()
    return unpack(values, 1, packet.count)
end
local function bytes(hex)
    if #hex % 2 ~= 0 or hex:find("[^0-9a-f]") then error("Invalid byte sequence") end
    return (hex:gsub("..", function(pair) return string.char(tonumber(pair, 16)) end))
end
local emitting
local listenerHandles = {}
request = function(input)
    local args = decode(input, 1, nil)
    local op, key, value = args[1], args[2], args[3]
    if op == "names" then
        local names = {}
        for name in pairs(natives) do names[#names + 1] = name end
        return encode(names)
    elseif op == "invoke" then
        return invokeNative(key, value)
    elseif op == "native" then
        local ok, response = pcall(nativeCall, key, unpack(args, 3))
        if not ok then return "!" .. tostring(response) end
        return response
    elseif op == "register" then
        return encode(natives[key](incoming(value)))
    elseif op == "http" then
        SetHttpHandler(key and function(req, res)
            local register = req.setDataHandler
            req.setDataHandler = function(handler)
                register(function(body) handler(encodeBody(body)) end)
            end
            local write = res.write
            res.write = function(data, binary) write(binary and bytes(data) or data) end
            local data, refs = arguments(nil, req, res)
            dispatch(encode({{http = true}, data, refs}), request)
        end or nil)
    elseif op == "listen" then
        if value then RegisterNetEvent(key) end
        if args[5] then rawListeners[key] = true end
        if args[4] then
            listenerHandles[key] = AddEventHandler(key, function(...)
                local payload = rawPayload()
                if emitting and emitting.event == key and source == "" then
                    local packet = emitting
                    emitting = nil
                    dispatch(encode({packet, "", {}, {}}), request)
                    return
                end
                local packet = {event = key}
                if payload then
                    local message
                    message, packet.wire = rawEvent(key, source or "", payload)
                    if message then
                        dispatch(message, request)
                        return
                    end
                end
                local values, refs = arguments(key, ...)
                dispatch(encode({packet, source or "", values, refs}), request)
            end)
        end
    elseif op == "unlistenRaw" then
        rawListeners[key] = nil
    elseif op == "unlisten" then
        rawListeners[key] = nil
        RemoveEventHandler(listenerHandles[key])
        listenerHandles[key] = nil
    elseif op == "export" then
        local resource = exports[key]
        local found, invoke = pcall(function() return resource[value] end)
        if not found then return encode({error = tostring(invoke):match("No such export.*") or tostring(invoke)}) end
        local ticket, ok, result
        local yielded = Citizen.CreateThreadNow(function()
            local results = table.pack(pcall(invoke, resource, incoming(args[4])))
            ok, result = results[1], results[2]
            if ok and results.n > 2 then result = {unpack(results, 2, results.n)} end
            if not ticket or stopped then return end
            waitingExports = waitingExports - 1
            local encoded, reply
            if ok then encoded, reply = pcall(encodeResult, ticket, result) end
            if not encoded then
                reply = encode({{returned = ticket, error = exportError(key, value, ok and reply or result)}})
            end
            dispatch(reply, request)
        end)
        if not yielded then
            if not ok then return encode({error = exportError(key, value, result)}) end
            return encodeResult(nil, result)
        end
        nextExport = nextExport + 1
        waitingExports = waitingExports + 1
        ticket = nextExport
        return encode({ticket = ticket})
    elseif op == "callback" then
        local fn = assert(callbacks[key], "Expired Lua callback")
        return encodeResult(nil, fn(incoming(value)))
    elseif op == "makeRef" then
        return encode(Citizen.GetFunctionReference((incoming(key))))
    elseif op == "callRef" then
        local ok, response = pcall(Citizen.InvokeFunctionReference, key, bytes(value))
        if not ok then return "!" .. tostring(response) end
        return encode((response:gsub(".", function(byte) return ("%02x"):format(byte:byte()) end)))
    elseif op == "release" then
        for _, id in ipairs(key) do forget(id) end
    elseif op == "bag" then
        SetStateBagValue(key, value, bytes(args[4]), args[5], args[6])
    elseif op == "watch" then
        local cookie = AddStateBagChangeHandler(key, value, function(...)
            local data = arguments(nil, ...)
            dispatch(encode({{state = args[4]}, data}), request)
        end)
        return encode(cookie)
    elseif op == "unwatch" then
        RemoveStateBagChangeHandler(key)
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
            if value == "GetPlayerPed" and not (departing and departing.id == tostring(args[4])) then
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
    elseif op == "client" then
        TriggerClientEvent(unpack(args, 2))
    elseif op == "latent" then
        TriggerLatentClientEvent(unpack(args, 2))
    elseif op == "ace" then
        return encode(not not IsPlayerAceAllowed(key, value))
    elseif op == "emitPacked" then
        local payload = bytes(value)
        local previous = emitting
        emitting = {event = key, payload = value}
        local ok, err = pcall(TriggerEventInternal, key, payload, #payload)
        emitting = previous
        if not ok then error(err, 0) end
    elseif op == "addCommand" then
        addCommand(key, value, args[4])
    elseif op == "addExport" then
        addExport(key)
    elseif op == "emit" then
        local payload = packArguments(incoming(value))
        TriggerEventInternal(key, payload, #payload)
    else
        error("Unsupported Node request")
    end
    return "null"
end
local startup = decode(dispatch("", request))
if startup.core then
    CreateThread(function()
        while true do
            Wait(250)
            for _, entry in pairs(tracked) do pcall(rememberPed, entry) end
        end
    end)
    AddEventHandler("playerDropped", function(reason)
        local id = tostring(source)
        departing, tracked[id] = tracked[id] or {id = id}, nil
        pcall(rememberPed, departing)
        local ok, err = pcall(dispatch, encode({0, source, reason}), request)
        departing = nil
        if not ok then error(err) end
    end)
end
function addCommand(name, index, restricted)
    RegisterCommand(name, function(source, args, raw)
        dispatch(encode({index, source, args, raw}), request)
    end, restricted)
end
for index, command in ipairs(startup.commands) do addCommand(command[1], index, command[2]) end
local function reference(value)
    return type(value) == "function" or type(value) == "table" and value.__cfx_functionReference ~= nil
end
local transactions = {}
local function databaseStrings(value, seen)
    if type(value) == 'string' and not utf8.len(value) then
        return (value:gsub('[\128-\255]', function(byte) return utf8.char(byte:byte()) end))
    end
    if type(value) ~= 'table' then return value end
    if seen[value] then return seen[value] end
    local copy = {}
    seen[value] = copy
    for key, item in pairs(value) do copy[key] = databaseStrings(item, seen) end
    return copy
end

local function databaseValue(entry)
    for _, info in ipairs(entry.types or {}) do
        local parent, key = entry, 'value'
        for _, part in ipairs(info[2]) do
            parent, key = parent[key], part
        end
        local value = parent[key]
        if info[1] == 'bytes' then
            local count = #value
            for i = 1, count do value[i - 1] = value[i] end
            value[count] = nil
        elseif info[1] == 'double' then
            parent[key] = value + 0.0
        end
    end
    return entry.value
end

local function submit(name, args)
    if args.parameters then args.parameters = databaseStrings(args.parameters, {}) end
    local response = decode(dispatch(encode({name, args}), request))
    if response.error then error(response.error) end
    return response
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
function addExport(name)
    exports(name, function(...)
        if stopped then error("Node resource stopped") end
        if startup.database then return databaseRequest(name, ...) end
        local data, refs = arguments(nil, ...)
        return exportResult(decode(dispatch(encode({name, data, refs}), request)))
    end)
end
for _, name in ipairs(startup.exports) do addExport(name) end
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
            local value = entry.value
            if startup.database then value = databaseValue(entry) or value end
            if entry.packet then value = incoming(entry.packet) end
            finish(entry.ticket, value, entry.error)
        end
    end
end
return request, settle
