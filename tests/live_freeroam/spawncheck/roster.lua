CreateThread(function()
    local previous = -1
    while true do
        local players = GetPlayers()
        if #players ~= previous then
            previous = #players
            for _, player in ipairs(players) do
                assert(type(player) == 'string')
                assert(#GetPlayerIdentifiers(player) == GetNumPlayerIdentifiers(player))
                assert(GetPlayerEP(player) == GetPlayerEndpoint(player))
            end
            print(('FXBASE_ROSTER_OK count=%d'):format(previous))
        end
        Wait(500)
    end
end)
