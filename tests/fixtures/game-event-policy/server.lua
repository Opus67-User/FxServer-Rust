RegisterNetEvent('game_event_policy:set', function(stage)
    if stage == 'off' or stage == 'on' then
        local enabled = stage == 'on' and 'true' or 'false'
        SetConvar('sv_enableNetworkedSounds', enabled)
        SetConvar('sv_enableNetworkedScriptEntityStates', enabled)
    else
        assert(stage == 'default')
    end
    TriggerClientEvent('game_event_policy:settled', tonumber(source), stage)
end)
