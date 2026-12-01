local integer = Citizen.ResultAsInteger()
local string_result = Citizen.ResultAsString()
local invoke = Citizen.InvokeNative
local previous = {}
local stage = 0
local counts = { 0, 1, 2, 1, 0, 1 }

local function value(id, ...)
    local fields = {}
    local values = table.pack(...)
    for index = 1, values.n do
        local entry = values[index]
        fields[index] = (math.type(entry) or type(entry)) .. ':' .. tostring(entry)
    end
    print(('player-roster %s %d %s'):format(id, values.n, table.concat(fields, '|')))
end

value('pre-snapshot', GetPlayerFromIndex(0), invoke(0xc8a9ce08, 0, string_result))
local timer = SetTimeout(60000, function() value('canceled-fired') end)
value('cancel-timer', math.type(timer), ClearTimeout(timer), ClearTimeout(timer))

local function poll()
    local stale = {}
    for index in ipairs(previous) do
        stale[index] = GetPlayerFromIndex(index - 1) ~= nil
    end
    local count = GetNumPlayerIndices()
    if count == counts[stage + 1] then
        stage = stage + 1
        local prefix = 'stage-' .. stage
        value(prefix .. '-count', count, invoke(0x63d13184, integer))
        value(prefix .. '-bounds', GetPlayerFromIndex(-1), GetPlayerFromIndex(count))
        value(prefix .. '-missing', DoesPlayerExist('999999999'), GetPlayerName('invalid'))
        if #previous > count then
            local vanished, absent = 0, 0
            for index, id in ipairs(previous) do
                if not stale[index] then vanished = vanished + 1 end
                if not DoesPlayerExist(id) and GetPlayerName(id) == nil then absent = absent + 1 end
            end
            value(prefix .. '-dropped', vanished, absent)
        end
        local ids = {}
        for index = 0, count - 1 do
            local id = GetPlayerFromIndex(index)
            ids[index + 1] = id
            local name = GetPlayerName(id)
            value(prefix .. '-index-' .. index,
                type(id), type(name), #name > 0,
                id == invoke(0xc8a9ce08, index, string_result),
                name == invoke(0x406b4b20, id, string_result))
            value(prefix .. '-exists-' .. index, DoesPlayerExist(id),
                invoke(0x12038599, id),
                invoke(0x12038599, id, integer),
                name == GetPlayerName(tonumber(id)),
                DoesPlayerExist(' ' .. id .. 'suffix'))
        end
        previous = ids
        value(prefix .. '-complete')
    end
    if stage < #counts then SetTimeout(150, poll) end
end

SetTimeout(0, poll)
