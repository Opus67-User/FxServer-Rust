local request = __txAdminMenuRequest
__txAdminMenuRequest = nil
TX_ADMINS = {}
if not TX_SERVER_MODE or not TX_MENU_ENABLED then return end

local useLatentEvents = GetConvarBool('sv_enableNetEventReassembly', true)
local sessions = {}
local failed = {}
local replyRate = 500000
local vehicleKinds = {automobile = 1, bike = 2, boat = 3, heli = 4, plane = 5, submarine = 6, trailer = 7, train = 8}

local function replyWhenReady(id, session, poll, callback, waitForAuth)
    local receive
    local tries = 0
    local function retry()
        tries = tries + 1
        SetTimeout(tries <= 10 and 0 or 50, receive)
    end
    function receive()
        if sessions[id] ~= session then return end
        if waitForAuth and session.checking then
            return retry()
        end
        local status, body, html = poll()
        if not status then
            retry()
        elseif status == 410 then
            sessions[id], TX_ADMINS[id] = nil, nil
        else
            callback(status, body, html)
        end
    end
    SetTimeout(0, receive)
end

local function close(id)
    local session = sessions[id]
    sessions[id], TX_ADMINS[id] = nil, nil
    for _, pending in ipairs({session.pending, session.live}) do
        for _, respond in ipairs(pending) do respond(403, '{}') end
    end
end

local function reject(id, reason)
    close(id)
    failed[id] = GetGameTimer()
    TriggerClientEvent('txcl:setAdmin', tonumber(id), false, false, reason)
    TriggerEvent('txAdmin:events:adminAuth', {netid = tonumber(id), isAdmin = false})
end

local function authenticate(id)
    local src = tonumber(id)
    if not src or not DoesPlayerExist(src) then return end
    if sessions[id] and sessions[id].checking then return end
    if failed[id] and GetGameTimer() - failed[id] < 15000 then return end
    local session = sessions[id] or {pending = {}, live = {}}
    session.checking = true
    sessions[id], TX_ADMINS[id] = session, nil
    local poll = request and request(src, 'GET', '/auth/self', '')
    if not poll then
        return reject(id, 'A verified license and txAdmin account are required.')
    end
    replyWhenReady(id, session, poll, function(status, body)
        if status ~= 200 then
            return reject(id, status == 403 and 'nui_admin_not_found' or 'txAdmin unavailable')
        end
        local ok, account = pcall(json.decode, body)
        if not ok or type(account) ~= 'table' or account.logout or type(account.name) ~= 'string'
            or type(account.permissions) ~= 'table' then
            return reject(id, 'Invalid txAdmin response')
        end
        session.checking = false
        failed[id] = nil
        TX_ADMINS[id] = {username = account.name, perms = account.permissions}
        local players = {}
        for _, player in ipairs(GetPlayers()) do
            players[#players + 1] = {tonumber(player), GetPlayerName(player)}
        end
        TriggerClientEvent('txcl:plist:setInitial', src, players)
        TriggerClientEvent('txcl:setAdmin', src, account.name, account.permissions)
        TriggerEvent('txAdmin:events:adminAuth', {netid = src, isAdmin = true, username = account.name})
    end)
end

RegisterNetEvent('txsv:checkIfAdmin', function()
    authenticate(tostring(source))
end)

AddEventHandler('playerDropped', function()
    local id = tostring(source)
    sessions[id], failed[id], TX_ADMINS[id] = nil, nil, nil
    for admin in pairs(TX_ADMINS) do
        TriggerClientEvent('txcl:plist:updatePlayer', tonumber(admin), tonumber(id), false)
    end
end)

AddEventHandler('playerJoining', function()
    if not next(TX_ADMINS) then return end
    local id, name = tonumber(source), GetPlayerName(source)
    for admin in pairs(TX_ADMINS) do
        TriggerClientEvent('txcl:plist:updatePlayer', tonumber(admin), id, name)
    end
end)

AddEventHandler('txAdmin:events:adminsUpdated', function()
    local open = {}
    for id in pairs(sessions) do open[#open + 1] = id end
    for _, id in ipairs(open) do close(id) end
    failed = {}
    TriggerClientEvent('txcl:reAuth', -1)
    TriggerEvent('txAdmin:events:adminAuth', {netid = -1, isAdmin = false})
end)

RegisterNetEvent('txsv:req:plist:getDetailed', function()
    if not TX_ADMINS[tostring(source)] then return end
    local players, admins = {}, {}
    for _, player in ipairs(GetPlayers()) do
        local ped = GetPlayerPed(player)
        local entry = {tonumber(player), -1, -1}
        if ped ~= 0 and DoesEntityExist(ped) then
            local coords = GetEntityCoords(ped)
            local vehicle = GetVehiclePedIsIn(ped, false)
            local maximum = GetEntityMaxHealth(ped)
            if maximum > 0 then entry[2] = math.floor(GetEntityHealth(ped) * 100 / maximum) end
            entry[3] = vehicle == 0 and 0 or vehicleKinds[GetVehicleType(vehicle)] or -1
            entry[4], entry[5] = math.floor(coords.x), math.floor(coords.y)
            entry[6] = GetPlayerName(player)
        end
        players[#players + 1] = entry
        if TX_ADMINS[tostring(player)] then admins[#admins + 1] = tonumber(player) end
    end
    TriggerClientEvent('txcl:plist:setDetailed', source, players, admins)
end)

RegisterNetEvent('txsv:webpipe:req', function(callback, method, path, _, body)
    local src = tonumber(source)
    local id = tostring(src)
    if type(callback) ~= 'number' or not math.tointeger(callback) or callback < 1 or callback > 2048 then return end
    local function respond(status, data, html)
        local headers = {['Content-Type'] = html and 'text/html; charset=utf-8' or 'application/json'}
        if html then
            headers['Content-Security-Policy'] = 'frame-ancestors https://monitor/ https://cfx-nui-monitor/ nui://game/'
        end
        if useLatentEvents and TX_ADMINS[id] then
            TriggerLatentClientEvent('txcl:webpipe:resp', src, replyRate, callback, status, data, headers)
        else
            TriggerClientEvent('txcl:webpipe:resp', src, callback, status, data, headers)
        end
    end
    local session = sessions[id]
    if not session or not TX_ADMINS[id] then return respond(403, '{}') end
    if type(method) ~= 'string' or type(path) ~= 'string' or type(body) ~= 'string' or #path > 500 then
        return respond(400, '{}')
    end
    local live = path:match('^/?socket%.io/') ~= nil
    local queue = live and session.live or session.pending
    if #queue >= (live and 16 or 4) then return respond(429, '{}') end
    local poll = request(src, method, path, body)
    if not poll then return respond(403, '{}') end
    table.insert(queue, respond)
    replyWhenReady(id, session, poll, function(status, data, html)
        for i, pending in ipairs(queue) do
            if pending == respond then
                table.remove(queue, i)
                break
            end
        end
        respond(status, data, html)
    end, true)
end)

AddEventHandler('txsv:logger:menuEvent', function(src, action, allowed)
    if not allowed or not TX_ADMINS[tostring(src)] then return end
    PrintStructuredTrace(json.encode({type = 'txAdminLogData', logs = {{
        src = src, type = 'MenuEvent', ts = os.time() * 1000, data = {action = action, message = action}
    }}}))
end)
