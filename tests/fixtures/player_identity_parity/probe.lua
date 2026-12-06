local function record(tag, ...)
    local result = {}
    for i = 1, select('#', ...) do
        local value = select(i, ...)
        result[i] = type(value) .. '=' .. tostring(value)
    end
    print('IDENTITY-PARITY|' .. tag .. '|' .. table.concat(result, '|'))
end

local function missing()
    record('missing', GetPlayerGuid('9999'), GetPlayerEndpoint('9999'),
        Citizen.InvokeNative(0xE52D9680, '9999', Citizen.ResultAsString()),
        Citizen.InvokeNative(0xFEE404F9, '9999', Citizen.ResultAsString()))
end
local seen
local function poll()
    if GetNumPlayerIndices() > 0 then
        local player = GetPlayerFromIndex(0)
        if not seen and player then
            local guid = GetPlayerGuid(player)
            local endpoint = GetPlayerEndpoint(player)
            record('guid', type(guid), type(guid) == 'string' and guid:match('^%d+$') ~= nil,
                guid == GetPlayerGuid(tonumber(player)),
                guid == GetPlayerGuid(' +' .. player .. 'suffix'),
                guid == Citizen.InvokeNative(0xE52D9680, player, Citizen.ResultAsString()))
            record('endpoint', type(endpoint), endpoint == '127.0.0.1',
                endpoint == GetPlayerEndpoint(player .. '\0ignored'),
                endpoint == Citizen.InvokeNative(0xFEE404F9, player, Citizen.ResultAsString()))
            seen = player
            record('connected')
        end
    elseif seen then
        record('disconnected', GetPlayerGuid(seen), GetPlayerEndpoint(seen))
        record('complete')
        return
    end
    SetTimeout(60, poll)
end
missing()
record('ready')
SetTimeout(60, poll)
