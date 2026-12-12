if GetConvar('txAdminServerMode', 'false') == 'true' then
    local events = {
        adminsUpdated = true, configChanged = true, actionRevoked = true,
        adminAuth = true, consoleCommand = true, healedPlayer = true,
        playerHealed = true, playerWhitelisted = true, skippedNextScheduledRestart = true,
        scheduledRestartSkipped = true, whitelistPlayer = true, whitelistPreApproval = true,
        whitelistRequest = true, announcement = true, scheduledRestart = true,
        playerDirectMessage = true, playerKicked = true, playerWarned = true,
        playerBanned = true, serverShuttingDown = true
    }
    RegisterCommand('txaevent', function(source, args)
        if source ~= 0 or GetInvokingResource() ~= nil then return end
        local name, payload = args[1], args[2]
        if not events[name] or type(payload) ~= 'string' then return end
        local ok, data = pcall(json.decode, (payload:gsub(utf8.char(0x037E), ';')))
        if ok and type(data) == 'table' then
            TriggerEvent('txAdmin:events:' .. name, data)
        end
    end, true)

    AddEventHandler('playerJoining', function()
        local id = tonumber(source)
        if not id or id <= 0 then return end
        local name = GetPlayerName(id)
        if not name then return end
        PrintStructuredTrace(('{"type":"txAdminPlayerlistEvent","event":"playerJoining","id":%d,"player":{"name":%s,"ids":[],"hwids":[]}}'):format(id, json.encode(name)))
    end)

    AddEventHandler('playerDropped', function(reason, resource, category)
        local id = tonumber(source)
        if not id or id <= 0 then return end
        PrintStructuredTrace(json.encode({
            type = 'txAdminPlayerlistEvent',
            event = 'playerDropped',
            id = id,
            reason = reason,
            resource = resource,
            category = category
        }))
    end)

    CreateThread(function()
        while true do
            PrintStructuredTrace('{"type":"txAdminHeartBeat"}')
            Wait(3000)
        end
    end)
end
