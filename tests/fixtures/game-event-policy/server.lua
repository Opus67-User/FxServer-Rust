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

local function describe(value)
    if type(value) ~= 'table' then
        return math.type(value) == 'float' and ('%.5f'):format(value) or tostring(value)
    end
    local fields = {}
    for key, entry in pairs(value) do
        fields[#fields + 1] = tostring(key) .. '=' .. describe(entry)
    end
    table.sort(fields)
    return '{' .. table.concat(fields, ',') .. '}'
end

for _, name in ipairs({'giveWeaponEvent', 'removeWeaponEvent', 'removeAllWeaponsEvent',
    'weaponDamageEvent', 'weaponDamageReply', 'startProjectileEvent', 'fireEvent', 'explosionEvent'}) do
    AddEventHandler(name, function(sender, event)
        if name == 'removeAllWeaponsEvent' or name == 'weaponDamageReply' or name == 'fireEvent' then
            CancelEvent()
        end
        if name == 'fireEvent' then
            for _, fire in ipairs(event[1]) do
                assert(type(fire.v4) == 'boolean' and type(fire.v12) == 'boolean')
                fire.v4, fire.v12 = 'boolean', 'boolean'
            end
        end
        TriggerClientEvent('game_event_policy:extra', tonumber(sender), sender, name .. describe(event))
    end)
end
