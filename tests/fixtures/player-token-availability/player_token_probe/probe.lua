local hash = Citizen.InvokeNative
local count_hash = 0x619e4a3d
local token_hash = 0x54c06897

local function classify(value, ok)
    if not ok then
        if type(value) == 'string' and value:find('Argument at index 0 was null.', 1, true) then
            return 'error=null-source'
        end
        return 'error=redacted'
    end
    local kind = type(value)
    if kind == 'boolean' or kind == 'nil' then
        return kind .. '=' .. tostring(value)
    end
    if kind == 'number' and value == 0 then
        return math.type(value) .. '=0'
    end
    return kind .. '=redacted'
end

local function record(case, fn, ...)
    local result = table.pack(pcall(fn, ...))
    local fields = { 'PLAYER-TOKEN', case, tostring(result[1]), tostring(result.n - 1) }
    for index = 2, result.n do
        fields[#fields + 1] = classify(result[index], result[1])
    end
    print(table.concat(fields, '|'))
end

local function probe(phase, player)
    local call = function(label, fn, ...) record(phase .. '.' .. label, fn, ...) end
    call('count', GetNumPlayerTokens, player)
    call('count.hash', hash, count_hash, player, Citizen.ResultAsInteger())
    call('token.zero', GetPlayerToken, player, 0)
    call('token.zero.hash', hash, token_hash, player, 0, Citizen.ResultAsString())
    call('token.negative', GetPlayerToken, player, -1)
    call('token.negative.hash', hash, token_hash, player, -1, Citizen.ResultAsString())
    call('token.outside', GetPlayerToken, player, 2147483647)
    call('token.outside.hash', hash, token_hash, player, 2147483647, Citizen.ResultAsString())
    call('token.omitted-index', GetPlayerToken, player)
    call('token.omitted-index.hash', hash, token_hash, player, Citizen.ResultAsString())
    call('token.nil-index', GetPlayerToken, player, nil)
    call('token.nil-index.hash', hash, token_hash, player, nil, Citizen.ResultAsString())
end

RegisterCommand('observe_player_tokens', function(player)
    SetTimeout(0, function()
        assert(player ~= 0 and DoesPlayerExist(tostring(player)), 'probe requires an admitted player')
        print('PLAYER-TOKEN|admitted')
        probe('absent', '65534')
        probe('connected', tostring(player))
        record('connected.numeric-source', GetNumPlayerTokens, player)
        record('nil.count', GetNumPlayerTokens)
        record('nil.count.hash', hash, count_hash, nil, Citizen.ResultAsInteger())
        record('nil.token', GetPlayerToken)
        record('nil.token.hash', hash, token_hash, nil, Citizen.ResultAsString())
        TriggerClientEvent('player_tokens:complete', player, true)
        SetTimeout(250, function()
            print('PLAYER-TOKEN|complete')
        end)
    end)
end, false)
