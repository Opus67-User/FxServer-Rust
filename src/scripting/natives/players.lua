local append = table.insert

GetPlayerEP = GetPlayerEndpoint

function GetPlayers()
    local players = {}
    for index = 0, GetNumPlayerIndices() - 1 do
        append(players, GetPlayerFromIndex(index))
    end
    return players
end

function GetPlayerIdentifiers(player)
    local identifiers = {}
    for index = 0, GetNumPlayerIdentifiers(player) - 1 do
        append(identifiers, GetPlayerIdentifier(player, index))
    end
    return identifiers
end

function GetPlayerTokens(player)
    local tokens = {}
    for index = 0, GetNumPlayerTokens(player) - 1 do
        append(tokens, GetPlayerToken(player, index))
    end
    return tokens
end
