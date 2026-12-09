local target
AddEventHandler('playerConnecting', function()
    print('SIGNED-PROBE|connecting')
end)
AddEventHandler('playerJoining', function()
    target = tostring(source)
    local player = target
    SetTimeout(150, function()
        if target ~= player then return end
        local count = GetNumPlayerTokens(player)
        local hashCount = Citizen.InvokeNative(0x619e4a3d, player, Citizen.ResultAsInteger())
        local first = GetPlayerToken(player, 0)
        local hashed = Citizen.InvokeNative(0x54c06897, player, 0, Citizen.ResultAsString())
        local invalid = GetPlayerToken(player, -1) == nil and GetPlayerToken(player, count) == nil
        local identity = type(GetPlayerIdentifierByType(player, 'fivem')) == 'string'
        print(('SIGNED-PROBE|tokens|count=%d|hashCount=%d|firstPresent=%s|firstMatches=%s|bounds=%s|fivemIdentity=%s'):format(
            count, hashCount, tostring(type(first) == 'string' and #first > 0),
            tostring(first == hashed), tostring(invalid), tostring(identity)))
    end)
end)
AddEventHandler('playerDropped', function()
    target = nil
end)
print('SIGNED-PROBE|ready')
