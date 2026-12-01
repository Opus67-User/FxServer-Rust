local asInteger = Citizen.ResultAsInteger()
local asString = Citizen.ResultAsString()
local function record(tag, ...)
    local result = {}
    for i = 1, select('#', ...) do
        local value = select(i, ...)
        result[i] = (math.type(value) or type(value)) .. '=' .. tostring(value)
    end
    print('SESSION-IDENTIFIERS|' .. tag .. '|' .. table.concat(result, '|'))
end

local function absent(tag, player)
    record(tag, GetNumPlayerIdentifiers(player), GetPlayerIdentifier(player, 0),
        GetPlayerIdentifierByType(player, 'ip'), GetPlayerIdentifierByType(player),
        Citizen.InvokeNative(0xFF7F66AB, player, asInteger),
        Citizen.InvokeNative(0x7302DBCF, player, 0, asString),
        Citizen.InvokeNative(0xA61C8FC6, player, 'ip', asString))
end

local firstTime, seen, checked
local function poll()
    if GetNumPlayerIndices() > 0 then
        local player = GetPlayerFromIndex(0)
        if player and not seen then
            firstTime = GetGameTimer()
            seen = player
            record('connected')
            SetTimeout(60, function() GetPlayerIdentifierByType(player) end)
        elseif player and not checked and GetGameTimer() - firstTime >= 2000 then
            local identifier = GetPlayerIdentifier(player, 0)
            record('identity-count', GetNumPlayerIdentifiers(player),
                GetNumPlayerIdentifiers(tonumber(player)),
                Citizen.InvokeNative(0xFF7F66AB, player, asInteger))
            record('identity-value', identifier == 'ip:127.0.0.1',
                GetPlayerIdentifier(player) == identifier,
                GetPlayerIdentifier(player, -1) == nil,
                GetPlayerIdentifier(player, 1) == nil,
                Citizen.InvokeNative(0x7302DBCF, player, 0, asString) == identifier)
            record('identity-type', GetPlayerIdentifierByType(player, 'ip') == identifier,
                GetPlayerIdentifierByType(player, 'i') == identifier,
                GetPlayerIdentifierByType(player, '') == identifier,
                GetPlayerIdentifierByType(player, 'IP') == nil,
                GetPlayerIdentifierByType(player, 'ip\0ignored') == identifier,
                Citizen.InvokeNative(0xA61C8FC6, player, 'ip', asString) == identifier)
            checked = true
            record('progress')
        end
    elseif seen then
        absent('disconnected', seen)
        record('complete')
        return
    end
    SetTimeout(60, poll)
end

absent('missing', '9999')
record('ready')
SetTimeout(60, poll)
