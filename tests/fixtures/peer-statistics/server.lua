local hash = 0x9a928294
local function read(id, index)
    return Citizen.InvokeNative(hash, id, index, Citizen.ResultAsInteger())
end

local function record(label, ...)
    local result = table.pack(...)
    local value = result[1]
    print('PEER-STATS|' .. label .. '|' .. result.n .. '|' .. (math.type(value) or type(value)) .. '|' .. tostring(value))
end

local function errors(label, call)
    if pcall then
        local ok, value = pcall(call)
        assert(not ok)
        record(label, value)
    else
        RegisterCommand('peer_stats_err_' .. label, function()
            print('PEER-STATS-ERR|' .. label)
            call()
        end, false)
    end
end

record('missing_named', GetPlayerPeerStatistics('999', 3))
record('missing_hash', read('999', 3))
record('missing_hash_default', Citizen.InvokeNative(hash, '999', 3))
record('missing_invalid', GetPlayerPeerStatistics('999', -1))
record('malformed_source', GetPlayerPeerStatistics('not a source', 8))
errors('null_named', function() GetPlayerPeerStatistics(false, 0) end)
errors('null_hash', function() read(nil, 0) end)

AddEventHandler('playerConnecting', function()
    record('pending_named', GetPlayerPeerStatistics(source, 3))
    record('pending_hash', read(tostring(source), 3))
    if pcall then
        errors('pending_invalid', function() GetPlayerPeerStatistics(source, 8) end)
    else
        print('PEER-STATS-ERR|pending_invalid')
        GetPlayerPeerStatistics(source, 8)
    end
end)

local function observe(id, phase)
    local source_str = tostring(id)
    for index = 0, 7 do
        record(phase .. '_named_' .. index, GetPlayerPeerStatistics(id, index))
        record(phase .. '_hash_' .. index, read(source_str, index))
    end
    record(phase .. '_ping', GetPlayerPing(id))
    record(phase .. '_omitted', GetPlayerPeerStatistics(id))
    record(phase .. '_wrapped', GetPlayerPeerStatistics(id, 259))
    record(phase .. '_negative_wrap', GetPlayerPeerStatistics(id, -253))
    record(phase .. '_float', GetPlayerPeerStatistics(id, 1.0))
    record(phase .. '_boolean', GetPlayerPeerStatistics(id, true))
    record(phase .. '_raw_integer_zero', Citizen.InvokeNative(hash, source_str, 0))
    record(phase .. '_prefix', GetPlayerPeerStatistics(' +' .. source_str .. 'suffix', 3))
    record(phase .. '_source_nul', GetPlayerPeerStatistics(source_str .. '\0ignored', 3))
    if phase == 'first' then
        errors('invalid_named', function() GetPlayerPeerStatistics(id, 8) end)
        errors('invalid_hash', function() read(source_str, -1) end)
        errors('string_index', function() GetPlayerPeerStatistics(id, '3') end)
        errors('raw_index', function() read(source_str, '3') end)
    end
    record(phase .. '_done', true)
end

AddEventHandler('playerJoining', function()
    local id = source
    SetTimeout(150, function() observe(id, 'first') end)
    SetTimeout(11500, function() observe(id, 'later') end)
end)

print('PEER-STATS|ready')
