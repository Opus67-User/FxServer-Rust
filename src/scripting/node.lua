local dispatch, readBag, extraNatives, encodeBody, isPlain, projectCallbacks, bytes, rawPayload, rawEvent, rawListeners, leaseCallback, releasedCallbacks = ...
local decode, jsonEncode, unpack, null = json.decode, json.encode, table.unpack, json.null
local packArguments, unpackArguments = msgpack.pack_args, msgpack.unpack
local options = {pretty = false, vectorarray = true, empty_table_as_array = true}
local function encode(value)
    return jsonEncode(value, options)
end
local owner = GetCurrentResourceName()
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
    SetPlayerDecoy = {3, 4, 5},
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
    local projected, refs = values, {}
    if not isPlain(values, null) then projected, refs = projectCallbacks(values, null) end
    for _, pair in ipairs(refs) do
        if type(pair[2]) ~= "string" then pair[2] = remember(pair[2]) end
    end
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
local nextTicket = 0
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
local nonFinite = {
    NaN = (("<d"):unpack("\1\0\0\0\0\0\xf0\x7f")),
    Infinity = math.huge,
    ["-Infinity"] = -math.huge,
}
function incoming(packet)
    if packet.packed then return unpack(unpackArguments(bytes(packet.packed)), 1, packet.count) end
    local values = packet.values
    for _, pair in ipairs(packet.callbacks) do
        local path, id = pair[1], pair[2]
        local parent = values
        for i = 1, #path - 1 do parent = parent[path[i]] end
        if type(id) == "string" then
            parent[path[#path]] = nonFinite[id]
        else
            local lease = leaseCallback(id)
            parent[path[#path]] = function(...)
                local data, refs = arguments(nil, ...)
                return exportResult(decode(dispatch(encode({{callback = lease()}, data, refs}), request)))
            end
        end
    end
    flushReleased()
    return unpack(values, 1, packet.count)
end
local function run(call, describe)
    local ticket, ok, result
    local yielded = Citizen.CreateThreadNow(function()
        local results = table.pack(pcall(call))
        ok, result = results[1], results[2]
        if ok and results.n > 2 then result = {unpack(results, 2, results.n)} end
        if not ticket or stopped then return end
        local encoded, reply
        if ok then encoded, reply = pcall(encodeResult, ticket, result) end
        if not encoded then
            reply = encode({{returned = ticket, error = describe(ok and reply or result)}})
        end
        dispatch(reply, request)
    end)
    if not yielded then
        if not ok then return encode({error = describe(result)}) end
        return encodeResult(nil, result)
    end
    nextTicket = nextTicket + 1
    ticket = nextTicket
    return encode({ticket = ticket})
end
local emitting
local listenerHandles, decoys = {}, {}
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
        return run(function() return invoke(resource, incoming(args[4])) end,
            function(message) return exportError(key, value, message) end)
    elseif op == "callback" then
        local fn = assert(callbacks[key], "Expired Lua callback")
        return run(function() return fn(incoming(value)) end, tostring)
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
    elseif op == "muted" then
        return encode(not not MumbleIsPlayerMuted(key))
    elseif op == "mute" then
        MumbleSetPlayerMuted(key, value)
    elseif op == "client" then
        TriggerClientEvent(key, value, incoming(args[4]))
    elseif op == "near" then
        return encode(TriggerClientEventInRadius(key, value, args[4], args[5], args[6], incoming(args[7])))
    elseif op == "decoy" then
        local id, names = false, {}
        natives.SetPlayerDecoy(key, value, args[4], args[5], args[6], args[7], args[8], function(decoy, control)
            id = decoy.id
            decoys[id] = control
            for name, fn in pairs(decoy) do
                if name ~= "getCoords" and type(fn) == "function" then names[#names + 1] = name end
            end
        end)
        return encode({id, names})
    elseif op == "decoyControl" then
        local control = decoys[key]
        local ok, answer = true
        if control then ok, answer = pcall(control, value, unpack(args, 4, 12)) end
        if not ok then return "!" .. tostring(answer):gsub("\nstack traceback:.*", "") end
        if answer == nil then
            decoys[key] = nil
            return "null"
        end
        return encode(answer)
    elseif op == "latent" then
        TriggerLatentClientEvent(key, value, args[4], incoming(args[5]))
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
function addCommand(name, index, restricted)
    RegisterCommand(name, function(source, args, raw)
        dispatch(encode({index, source, args, raw}), request)
    end, restricted)
end
for index, command in ipairs(startup.commands) do addCommand(command[1], index, command[2]) end
function addExport(name)
    exports(name, function(...)
        if stopped then error("Node resource stopped") end
        local data, refs = arguments(nil, ...)
        return exportResult(decode(dispatch(encode({name, data, refs}), request)))
    end)
end
for _, name in ipairs(startup.exports) do addExport(name) end
local function finish(ticket, value, err)
    local result = pending[ticket]
    pending[ticket] = nil
    if not result then return end
    if err then result:reject(err) else result:resolve(value) end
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
        local value = entry.value
        if entry.packet then value = incoming(entry.packet) end
        finish(entry.ticket, value, entry.error)
    end
end
return request, settle
