local function wait_for(predicate, limit)
    for _ = 1, limit do
        if predicate() then return true end
        Wait(100)
    end
    return false
end

CreateThread(function()
    if not wait_for(NetworkIsSessionStarted, 300) then return end
    if not wait_for(MumbleIsConnected, 300) then
        print('VOICE-LIVE|joined|false')
        return
    end
    MumbleSetVoiceChannel(450)
    local player = GetPlayerServerId(PlayerId())
    local joined = wait_for(function()
        return MumbleGetVoiceChannelFromServerId(player) == 450
    end, 150)
    print(('VOICE-LIVE|joined|%s'):format(tostring(joined)))
end)

RegisterCommand('voice_sample', function(_, args)
    MumbleSetTalkerProximity(15.0)
    local own = GetPlayerServerId(PlayerId())
    local remoteChannel = -1
    for _, player in ipairs(GetActivePlayers()) do
        if player ~= PlayerId() then
            remoteChannel = MumbleGetVoiceChannelFromServerId(GetPlayerServerId(player))
            break
        end
    end
    local proximity = MumbleGetTalkerProximity()
    print(('VOICE-LIVE|sample|%s|%s|%s|%s'):format(
        tostring(args[1]), tostring(MumbleGetVoiceChannelFromServerId(own)),
        tostring(remoteChannel), tostring(proximity)))
end, false)
