local table_insert = table.insert
GetPlayerEP = GetPlayerEndpoint
RconLog = function() end

function GetPlayerIdentifiers(player)
    local numIds = GetNumPlayerIdentifiers(player)
    local t = {}

    for i = 0, numIds - 1 do
        table_insert(t, GetPlayerIdentifier(player, i))
    end

    return t
end

function GetPlayerTokens(player)
    local numIds = GetNumPlayerTokens(player)
    local t = {}

    for i = 0, numIds - 1 do
        table_insert(t, GetPlayerToken(player, i))
    end

    return t
end

function GetPlayers()
    local num = GetNumPlayerIndices()
    local t = {}

    for i = 0, num - 1 do
        table_insert(t, GetPlayerFromIndex(i))
    end

    return t
end
