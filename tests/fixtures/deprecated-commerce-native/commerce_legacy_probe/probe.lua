local conversions = 0
local player = setmetatable({}, {
    __tostring = function()
        conversions = conversions + 1
        return '65535'
    end,
})
local cases = {
    {'can-start', CanPlayerStartCommerceSession, 0x429461c3, false},
    {'owns', DoesPlayerOwnSku, 0x167aba27, true},
    {'is-loaded', IsPlayerCommerceInfoLoaded, 0xbefe93f4, false},
    {'load', LoadPlayerCommerceData, 0xa8f63eab, false},
    {'request', RequestPlayerCommerceSession, 0x96f93cce, true},
}
local function record(case, form, ...)
    local result = table.pack(...)
    print(('LEGACY-COMMERCE|%s|%s|%d|%s|%s'):format(
        case, form, result.n, type(result[1]), tostring(result[1])))
end
for _, entry in ipairs(cases) do
    local name, named, hash, hasSku = table.unpack(entry)
    if hasSku then
        record(name, 'named', named(player, 123))
    else
        record(name, 'named', named(player))
    end
    record(name, 'named-missing', named())
    record(name, 'hash', Citizen.InvokeNative(hash, '65535', 123))
    record(name, 'hash-typed', Citizen.InvokeNative(hash, '65535', 123, Citizen.ResultAsInteger()))
end
print(('LEGACY-COMMERCE|conversions|%d'):format(conversions))
print('LEGACY-COMMERCE|done')
