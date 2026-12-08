local raw = Citizen.InvokeNative
local integer = Citizen.ResultAsInteger()
local vector = Citizen.ResultAsVector()

local function describe(result)
    local output = result[1]
    local kind = type(output)
    if kind == 'vector3' then output = ('%.5f,%.5f,%.5f'):format(output.x, output.y, output.z) end
    return ('%d:%s:%s'):format(result.n, kind, tostring(output))
end

RegisterNetEvent('player_wanted:query', function(stage)
    local player = stage == 'missing' and '60000' or tostring(source)
    if stage ~= 'missing' and stage ~= 'preclone' then assert(GetPlayerPed(player) ~= 0, 'missing admitted player clone') end
    local rows = {}
    local function record(label, named, hashed, typed)
        local row = ('PLAYER-WANTED|%s|%s|%s|%s|%s'):format(stage, label, describe(named), describe(hashed), describe(typed))
        print(row)
        rows[#rows + 1] = row
    end
    record('fake', table.pack(GetPlayerFakeWantedLevel(player)),
        table.pack(raw(0x0098d244, player)), table.pack(raw(0x0098d244, player, integer)))
    record('level', table.pack(GetPlayerWantedLevel(player)),
        table.pack(raw(0xbdcdd163, player)), table.pack(raw(0xbdcdd163, player, integer)))
    record('centre', table.pack(GetPlayerWantedCentrePosition(player)),
        table.pack(raw(0x821f2d2c, player)), table.pack(raw(0x821f2d2c, player, vector)))
    local function pursuit(label, last)
        record(label, table.pack(GetPlayerTimeInPursuit(player, last)),
            table.pack(raw(0x7ade63e1, player, last)), table.pack(raw(0x7ade63e1, player, last, integer)))
    end
    pursuit('pursuit', false)
    pursuit('last', true)
    pursuit('last-nil', nil)
    pursuit('last-2', 2)
    pursuit('last-256', 256)
    pursuit('last-257', 257)
    pursuit('last-float', 1.0)
    record('evading', table.pack(IsPlayerEvadingWantedLevel(player)),
        table.pack(raw(0x89a3881a, player)), table.pack(raw(0x89a3881a, player, integer)))
    TriggerClientEvent('player_wanted:receipt', source, stage, rows)
    if stage == 'wrap' then print('PLAYER-WANTED|done') end
end)

print('PLAYER-WANTED|ready')
