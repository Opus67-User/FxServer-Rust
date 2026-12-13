local hash = 0x1647F1CB
local raw = Citizen.InvokeNative
local named = GetEntityCoords(0)
local hashed = raw(hash, 0, Citizen.ResultAsVector())
print(('COORDS-PROBE|named-zero|%s|%s|%s'):format(type(named.x), type(named.y), type(named.z)))
print(('COORDS-PROBE|hash-zero|%s|%s|%s'):format(type(hashed.x), type(hashed.y), type(hashed.z)))
print(('COORDS-DETAIL|zero|%g|%g|%g|%g|%g|%g'):format(named.x, named.y, named.z, hashed.x, hashed.y, hashed.z))
print(('COORDS-PROBE|implicit-zero|%s'):format(tostring(raw(hash, 0))))
print(('COORDS-PROBE|integer-zero|%s'):format(tostring(raw(hash, 0, Citizen.ResultAsInteger()))))

RegisterCommand('coords_probe_error', function(_, args)
    if args[1] == 'missing' then
        local a = GetEntityCoords(187654)
        local b = raw(hash, 187654, Citizen.ResultAsVector())
        print(('COORDS-DETAIL|missing|%g|%g|%g|%g|%g|%g'):format(a.x, a.y, a.z, b.x, b.y, b.z))
    else
        raw(hash, 0, Citizen.ResultAsString())
    end
end, true)

print('COORDS-PROBE|done')
