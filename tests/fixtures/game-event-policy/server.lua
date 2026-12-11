RegisterNetEvent('game_event_policy:set', function(stage)
    if stage == 'off' or stage == 'on' then
        local enabled = stage == 'on' and 'true' or 'false'
        SetConvar('sv_enableNetworkedSounds', enabled)
        SetConvar('sv_enableNetworkedScriptEntityStates', enabled)
    elseif stage == 'block' then
        ExecuteCommand('block_net_game_event network_play_sound_event')
    elseif stage == 'unblock' then
        ExecuteCommand('unblock_net_game_event NETWORK_PLAY_SOUND_EVENT')
    else
        assert(stage == 'default')
    end
    TriggerClientEvent('game_event_policy:settled', tonumber(source), stage)
end)

AddEventHandler('clearPedTasksEvent', function(sender, event)
    if event.immediately then
        CancelEvent()
    end
    TriggerClientEvent('game_event_policy:clear', tonumber(sender), sender, event.pedId, event.immediately)
end)
