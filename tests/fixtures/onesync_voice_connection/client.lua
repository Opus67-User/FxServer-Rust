local function wait_for(predicate)
    for _ = 1, 150 do
        if predicate() then return true end
        Wait(100)
    end
    return false
end

CreateThread(function()
    if not wait_for(NetworkIsSessionStarted) then return end
    if not wait_for(MumbleIsConnected) then
        print('VOICE-PROBE|connected|false')
        return
    end
    print('VOICE-PROBE|connected|true')
    MumbleSetVoiceChannel(450)
    local player = GetPlayerServerId(PlayerId())
    local joined = wait_for(function()
        return MumbleGetVoiceChannelFromServerId(player) == 450
    end)
    print(('VOICE-PROBE|channel|%s'):format(tostring(joined)))
end)
