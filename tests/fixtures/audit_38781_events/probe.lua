local function record(case, ...)
    local fields = {'AUDIT38781', case}
    for i = 1, select('#', ...) do
        fields[#fields + 1] = tostring((select(i, ...)))
    end
    print(table.concat(fields, '|'))
end

local function check(case, fn)
    local ok, a, b, c = pcall(fn)
    record(case, ok, a, b, c)
end

local name = GetCurrentResourceName()
record('manifest', GetResourceMetadata(name, 'probe_coroutine', 0), GetResourceMetadata(name, 'probe_json', 0))
record('manifest-call', GetResourceMetadata(name, 'probe_resume', 0), GetResourceMetadata(name, 'probe_decode', 0))
check('clear', function()
    local id = SetTimeout(60000, function() end)
    local high = ClearTimeout(id + 0x100000000)
    return high, ClearTimeout(id)
end)
check('proxy', function()
    local writable = pcall(function() Player(7).x = 1 end)
    return Entity('7') == '7', Player('007').__data, writable
end)
check('proxy-input', function()
    local input = {}
    return Entity(input) == input, Player(input) == input, Player('invalid').__data
end)

local function proxyCases(label, object, tag)
    check(label .. '-tag', function()
        local decoded = msgpack.unpack(string.char(0xd4, tag, 55))
        return type(decoded), type(decoded) == 'table' and decoded.__data or nil, decoded == object
    end)
    check(label .. '-roundtrip', function()
        local packed = msgpack.pack(object)
        local decoded = msgpack.unpack(packed)
        local hex = packed:gsub('.', function(byte) return ('%02x'):format(byte:byte()) end)
        return hex, type(decoded) == 'table' and decoded.__data or nil, decoded == object
    end)
    check(label .. '-write', function()
        local ok, reason = pcall(function() object.extra = 1 end)
        return ok, not ok and tostring(reason):match('([^:]+)$') or nil, object.extra
    end)
end

proxyCases('entity', Entity(0), 41)
proxyCases('player', Player('007'), 42)

AddEventHandler('playerConnecting', function()
    record('connecting', GetPlayerName(source) ~= nil, GetPlayerPing(source), GetPlayerLastMsg(source))
end)

SetHttpHandler(function(request, response)
    response.writeHead(202, {['Content-Type'] = 'text/plain'})
    SetTimeout(1000, function() response.send('ok') end)
end)

AddEventHandler('onPedHealthChanged', function(...)
    record('health', ...)
end)

AddEventHandler('onPedDeath', function(...)
    record('death', ...)
end)
