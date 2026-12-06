local asInteger = Citizen.ResultAsInteger()
local function record(tag, ...)
    local result = {}
    for i = 1, select('#', ...) do
        local value = select(i, ...)
        result[i] = (math.type(value) or type(value)) .. '=' .. tostring(value)
    end
    print('PLAYER-BAG|' .. tag .. '|' .. table.concat(result, '|'))
end

local function fromHash(name)
    return Citizen.InvokeNative(0xA56135E0, name, asInteger)
end

local seen
local function poll()
    if GetNumPlayerIndices() > 0 then
        local player = GetPlayerFromIndex(0)
        if player and not seen then
            local bag = 'player:' .. player
            local netId = tonumber(player)
            record('lookup', GetPlayerFromStateBagName(bag) == netId,
                fromHash(bag) == netId, math.type(GetPlayerFromStateBagName(bag)))
            record('syntax', GetPlayerFromStateBagName('player:  +000' .. player .. 'next') == netId,
                GetPlayerFromStateBagName(bag .. '\0ignored') == netId,
                GetPlayerFromStateBagName('Player:' .. player),
                GetPlayerFromStateBagName('entity:' .. player),
                GetPlayerFromStateBagName('player:-' .. player))
            seen = bag
            record('progress')
        end
    elseif seen then
        record('disconnected', GetPlayerFromStateBagName(seen), fromHash(seen))
        record('complete')
        return
    end
    SetTimeout(60, poll)
end

record('missing', GetPlayerFromStateBagName('player:9999'), fromHash('player:9999'),
    GetPlayerFromStateBagName('global'), GetPlayerFromStateBagName('player:'), GetPlayerFromStateBagName(1))
record('ready')
SetTimeout(60, poll)
