local asInteger = Citizen.ResultAsInteger()
local function raw(hash, player)
    return Citizen.InvokeNative(hash, player, asInteger)
end

local function record(tag, ...)
    local result = {}
    for i = 1, select('#', ...) do
        local value = select(i, ...)
        result[i] = (math.type(value) or type(value)) .. '=' .. tostring(value)
    end
    print('CONNECTION-METRICS|' .. tag .. '|' .. table.concat(result, '|'))
end

local function absent(tag, player)
    record(tag, GetPlayerPing(player), GetPlayerLastMsg(player), GetPlayerTimeOnline(player),
        raw(0xFF1290D4, player), raw(0x427E8E6A, player), raw(0x67D2E605, player))
end

local function integerRange(value, lower, upper)
    return math.type(value) == 'integer' and value >= lower and value <= upper
end

local function sample(player)
    local ping = GetPlayerPing(player)
    local age = GetPlayerLastMsg(player)
    local online = GetPlayerTimeOnline(player)
    local rawPing = raw(0xFF1290D4, player)
    local rawAge = raw(0x427E8E6A, player)
    local rawOnline = raw(0x67D2E605, player)
    record('sample', integerRange(ping, 0, 1000), integerRange(rawPing, 0, 1000),
        integerRange(age, 0, 3000), integerRange(rawAge, 0, 3000),
        integerRange(online, 0, 120), integerRange(rawOnline, 0, 120),
        math.abs(online - rawOnline) <= 1)
    return online
end

local firstTime, firstOnline, seen, progressed
local function poll()
    if GetNumPlayerIndices() > 0 then
        local player = GetPlayerFromIndex(0)
        if player and not seen then
            firstTime = GetGameTimer()
            firstOnline = sample(player)
            seen = player
            record('connected')
        elseif player and not progressed and GetGameTimer() - firstTime >= 2500 then
            local online = sample(player)
            record('progress', online > firstOnline, online - firstOnline <= 5,
                GetPlayerTimeOnline(tonumber(player)) >= online)
            progressed = true
        end
    elseif seen then
        absent('disconnected', seen)
        record('complete')
        return
    end
    SetTimeout(60, poll)
end

absent('missing', '9999')
record('ready')
SetTimeout(60, poll)
