if GetConvar('txAdminServerMode', 'false') == 'true' then
    local intercom = __txAdminIntercom
    __txAdminIntercom = nil
    local shuttingDown = false
    local pendingWarnings = {}
    local initialWarnings = {}
    local pendingKicks = {}
    local function context()
        local mode = GetConvar('onesync', 'off')
        local enabled = mode == 'on' or mode == 'legacy'
        local position = GetConvar('txAdmin-menuAnnounceNotiPos', 'top-center')
        if not (position:match('^top%-') or position:match('^bottom%-')) then position = 'top-center' end
        local locale = GetConvar('txAdmin-locale', 'en')
        return {
            oneSync = {status = enabled, type = enabled and mode or nil},
            projectName = GetConvar('sv_projectName', ''),
            maxClients = GetConvarInt('sv_maxclients', 30),
            locale = locale == 'custom' and 'en' or locale,
            localeData = false,
            switchPageKey = GetConvar('txAdmin-menuPageKey', 'Tab'),
            txAdminVersion = GetConvar('txAdmin-version', '8.1.2'),
            alignRight = not not GetConvarBool('txAdmin-menuAlignRight', false),
            announceNotiPos = position
        }
    end
    local function updateContext()
        GlobalState.txAdminServerCtx = context()
    end
    RegisterNetEvent('txsv:req:serverCtx', function()
        TriggerClientEvent('txcl:setServerCtx', source, context())
    end)
    RegisterNetEvent('txsv:ackWarning', function(actionId)
        local id = tostring(source)
        if type(actionId) == 'string' and pendingWarnings[id] == actionId then
            pendingWarnings[id] = nil
            PrintStructuredTrace(json.encode({type = 'txAdminAckWarning', actionId = actionId}))
        end
    end)
    AddEventHandler('txAdmin:events:configChanged', updateContext)
    SetTimeout(0, updateContext)

    local function terminal(source)
        return source == 0 and GetInvokingResource() == nil
    end

    RegisterCommand('txaping', function()
        print('Pong! (txAdmin resource is running)')
        CancelEvent()
    end, true)

    RegisterCommand('txareportresources', function(source)
        if terminal(source) and intercom then intercom('resources') end
    end, true)

    RegisterCommand('txasetdebugmode', function(source, args)
        if not terminal(source) or (args[1] ~= '0' and args[1] ~= '1') then return end
        local enabled = args[1] == '1'
        SetConvarReplicated('txAdmin-debugMode', tostring(enabled))
        TriggerClientEvent('txcl:setDebugMode', -1, enabled)
    end, true)

    SetHttpHandler(function(request, response)
        response.writeHead(200, {['Content-Type'] = 'application/json'})
        if request.path == '/stats.json' then
            response.send(intercom and intercom('stats') or '{"error":"no heartbeat received"}')
        else
            response.send('{"error":"route not found"}')
        end
    end)

    for _, event in ipairs({
        'onResourceStarting', 'onResourceStart', 'onServerResourceStart',
        'onResourceStop', 'onServerResourceStop', 'onResourceListRefresh'
    }) do
        AddEventHandler(event, function(resource)
            PrintStructuredTrace(json.encode({
                type = 'txAdminResourceEvent', event = event, resource = resource
            }))
        end)
    end

    AddEventHandler('playerConnecting', function(_, reason)
        if shuttingDown then
            CancelEvent()
            reason('[txAdmin] Server is shutting down, try again in a few seconds.')
        end
    end)

    local function drop(target, message)
        if type(target) ~= 'number' or type(message) ~= 'string' then return end
        local players = target == -1 and GetPlayers() or {target}
        for _, id in ipairs(players) do
            DropPlayer(id, '[txAdmin] ' .. message)
        end
    end

    local function author(data, setting)
        if GetConvarBool(setting, false) then return GetConvar('txAdmin-serverName', 'txAdmin') end
        return data.author or 'anonym'
    end

    local function warn(data, fresh)
        if type(data) ~= 'table' or type(data.actionId) ~= 'string' or type(data.reason) ~= 'string'
            or not data.targetNetId or not DoesPlayerExist(data.targetNetId)
            or GetConvarBool('txAdmin-hideDefaultWarning', false) then return end
        pendingWarnings[tostring(data.targetNetId)] = data.actionId
        TriggerClientEvent('txcl:showWarning', data.targetNetId, author(data, 'txAdmin-hideAdminInPunishments'),
            data.reason, data.actionId, fresh)
    end

    RegisterCommand('txainitialdata', function(source, args)
        if not terminal(source) or type(args[1]) ~= 'string' then return end
        local ok, data = pcall(json.decode, (args[1]:gsub(utf8.char(0x037E), ';')))
        if not ok or type(data) ~= 'table' or type(data.netId) ~= 'number' then return end
        local id = math.tointeger(data.netId)
        if not id or id < 1 or id > 65535 then return end
        local warning = data.pendingWarn
        initialWarnings[id] = nil
        if type(warning) == 'table' and tonumber(warning.targetNetId) == id then
            initialWarnings[id] = warning
            SetTimeout(300000, function()
                if initialWarnings[id] == warning then initialWarnings[id] = nil end
            end)
        end
        CancelEvent()
    end, true)

    RegisterNetEvent('txsv:startedWalking', function()
        local id = tonumber(source)
        if not id or not initialWarnings[id] then return end
        local warning = initialWarnings[id]
        initialWarnings[id] = nil
        warn(warning, false)
    end)

    local function action(event, data)
        if event == 'serverShuttingDown' then
            shuttingDown = true
            drop(-1, data.message)
        elseif event == 'playerKicked' and type(data.reason) == 'string' then
            if type(data.target) ~= 'number' or type(data.dropMessage) ~= 'string' then return end
            local targets = data.target == -1 and GetPlayers() or {data.target}
            for _, target in ipairs(targets) do
                local id = tonumber(target)
                if id and DoesPlayerExist(id) and not pendingKicks[id] then
                    pendingKicks[id] = data
                    SetTimeout(0, function()
                        if pendingKicks[id] ~= data then return end
                        pendingKicks[id] = nil
                        drop(id, data.dropMessage)
                    end)
                end
            end
        elseif event == 'scheduledRestart' and not GetConvarBool('txAdmin-hideDefaultScheduledRestartWarning', false) then
            TriggerClientEvent('txcl:showAnnouncement', -1, data.translatedMessage, 'txAdmin')
        elseif event == 'announcement' and not GetConvarBool('txAdmin-hideDefaultAnnouncement', false) then
            TriggerClientEvent('txcl:showAnnouncement', -1, data.message, author(data, 'txAdmin-hideAdminInMessages'))
        elseif event == 'playerDirectMessage' and not GetConvarBool('txAdmin-hideDefaultDirectMessage', false) then
            TriggerClientEvent('txcl:showDirectMessage', data.target, data.message, author(data, 'txAdmin-hideAdminInMessages'))
        elseif event == 'playerWarned' then
            warn(data, true)
        elseif event == 'playerBanned' and type(data.targetIds) == 'table' and type(data.kickMessage) == 'string' then
            local banned = {}
            for _, value in pairs(data.targetIds) do
                if type(value) == 'string' and value ~= '' then banned[value] = true end
            end
            SetTimeout(0, function()
                for _, player in ipairs(GetPlayers()) do
                    for _, value in ipairs(GetPlayerIdentifiers(player)) do
                        if banned[value] then
                            DropPlayer(player, '[txAdmin] ' .. data.kickMessage)
                            break
                        end
                    end
                end
            end)
        end
    end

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
        if not terminal(source) then return end
        local name, payload = args[1], args[2]
        if not events[name] or type(payload) ~= 'string' then return end
        local ok, data = pcall(json.decode, (payload:gsub(utf8.char(0x037E), ';')))
        if ok and type(data) == 'table' then
            TriggerEvent('txAdmin:events:' .. name, data)
            action(name, data)
        end
    end, true)

    AddEventHandler('playerJoining', function()
        local id = tonumber(source)
        if not id or id <= 0 then return end
        pendingKicks[id] = nil
        local name = GetPlayerName(id)
        if not name then return end
        local ids = GetPlayerIdentifiers(id)
        local encoded = #ids > 0 and json.encode(ids) or '[]'
        local tokens = GetPlayerTokens(id)
        local hwids = #tokens > 0 and json.encode(tokens) or '[]'
        PrintStructuredTrace(('{"type":"txAdminPlayerlistEvent","event":"playerJoining","id":%d,"player":{"name":%s,"ids":%s,"hwids":%s}}'):format(id, json.encode(name), encoded, hwids))
    end)

    AddEventHandler('playerDropped', function(reason, resource, category)
        pendingWarnings[tostring(source)] = nil
        local id = tonumber(source)
        if not id or id <= 0 then return end
        initialWarnings[id] = nil
        pendingKicks[id] = nil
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
            if intercom then intercom('monitor') end
            Wait(3000)
        end
    end)
end
