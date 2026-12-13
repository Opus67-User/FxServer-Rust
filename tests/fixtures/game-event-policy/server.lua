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

AddEventHandler('respawnPlayerPedEvent', function(sender, event)
    if event.f100 then CancelEvent() end
    local values = {}
    for _, key in ipairs({'posX', 'posY', 'posZ', 'f64', 'f70', 'f72', 'f92', 'f96', 'f97', 'f99', 'f100', 'f80', 'f84', 'f88'}) do
        values[#values + 1] = tostring(event[key])
    end
    TriggerClientEvent('game_event_policy:respawn', tonumber(sender), sender, table.concat(values, ','))
end)

AddEventHandler('respawnPlayerPedReply', function(sender, event)
    if event.respawnFailedResult then CancelEvent() end
    TriggerClientEvent('game_event_policy:respawn', tonumber(sender), sender, tostring(event.respawnFailedResult))
end)

AddEventHandler('givePedScriptedTaskEvent', function(sender, event)
    if event.taskId == 1023 then CancelEvent() end
    TriggerClientEvent('game_event_policy:extra', tonumber(sender), sender, ('%d,%d'):format(event.entityNetId, event.taskId))
end)

AddEventHandler('ptFxEvent', function(sender, event)
    if event.isOnEntity then CancelEvent() end
    local fields = {}
    for _, key in ipairs({'effectHash', 'assetHash', 'posX', 'posY', 'posZ', 'offsetX', 'offsetY', 'offsetZ',
        'rotX', 'rotY', 'rotZ', 'scale', 'axisBitset', 'isOnEntity', 'entityNetId', 'f109', 'f92', 'f110',
        'f105', 'f106', 'f107', 'f111', 'f100'}) do
        local value = event[key]
        fields[#fields + 1] = math.type(value) == 'float' and ('%.5f'):format(value) or tostring(value)
    end
    TriggerClientEvent('game_event_policy:extra', tonumber(sender), sender, table.concat(fields, ','))
end)
