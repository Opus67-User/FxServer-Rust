local integer = Citizen.ResultAsInteger()

local function metrics(stage, id)
    local ping = GetPlayerPing(id)
    local rawPing = Citizen.InvokeNative(0xFF1290D4, tostring(id), integer)
    local age = GetPlayerLastMsg(id)
    local rawAge = Citizen.InvokeNative(0x427E8E6A, tostring(id), integer)
    print(('DROP-METRICS|%s|%s|%s|%s|%s|%s|%s'):format(
        stage, id, GetPlayerName(id) ~= nil, ping, rawPing, age, rawAge))
end

AddEventHandler('playerConnecting', function()
    metrics('connecting', source)
end)

AddEventHandler('playerJoining', function(previous)
    metrics('previous', previous)
    metrics('joined', source)
end)

AddEventHandler('playerDropped', function()
    metrics('dropped', source)
end)

RegisterCommand('drop_metrics', function(caller, args)
    if caller == 0 and args[1] then metrics('after', args[1]) end
end, true)
