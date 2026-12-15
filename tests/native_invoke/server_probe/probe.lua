server_records = {}
local function record(id, fn, ...)
    local result = table.pack(pcall(fn, ...))
    local fields = {'SERVERTEST', id, tostring(result.n - 1), tostring(result[1])}
    for i = 2, result.n do
        local value = result[i]
        fields[#fields + 1] = (math.type(value) or type(value)) .. '=' .. tostring(value):gsub('\n.*', '')
    end
    local line = table.concat(fields, '|')
    server_records[#server_records + 1] = line
    print(line)
end

local calls = {
    {'private', FlagServerAsPrivate, 0x13b6855d},
    {'ban', TempBanPlayer, 0x1e35dbba},
    {'tokens', GetNumPlayerTokens, 0x619e4a3d},
    {'token', GetPlayerToken, 0x54c06897},
    {'owns', DoesPlayerOwnSkuExt, 0xdef0480b},
    {'loaded', IsPlayerCommerceInfoLoadedExt, 0x1d14f4fe},
    {'load', LoadPlayerCommerceDataExt, 0x7995539e}
}
for _, call in ipairs(calls) do
    local function hash(...)
        return Citizen.InvokeNative(call[3], ...)
    end
    for i, args in ipairs({{}, {false}, {true}, {0}, {'99999'}, {'99999', 'why'}, {'99999\0end', -1}, {{__data = '99999'}, 0}, {{}, 5}}) do
        record(call[1] .. '-named-' .. i, call[2], table.unpack(args))
        record(call[1] .. '-hash-' .. i, hash, table.unpack(args))
    end
end
FlagServerAsPrivate(false)
for i, heading in ipairs({0.0, 60.0, -45.0, 180.0, 270.0, 359.75, 720.25, 90.0, -90.0, 135.0, 225.0, 360.0, -360.0}) do
    local car = CreateVehicleServerSetter('blista', 'automobile', 25.25, -50.5, 64.0, heading)
    record('rotation-' .. i, GetEntityRotation, car)
    record('heading-' .. i, GetEntityHeading, car)
    record('lights-' .. i, GetVehicleLightsState, car)
    record('colours-' .. i, GetVehicleColours, car)
    record('plate-' .. i, GetVehicleNumberPlateText, car)
    record('lock-' .. i, GetVehicleDoorLockStatus, car)
end
print('SERVERTEST-END')
