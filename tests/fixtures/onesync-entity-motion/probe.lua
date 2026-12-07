local raw = Citizen.InvokeNative
local vector = Citizen.ResultAsVector()
for _, probe in ipairs({
    {'velocity', GetEntityVelocity, 0xC14C9B6B},
    {'angular', GetEntityRotationVelocity, 0x9BF8A73F},
}) do
    local named = probe[2](0)
    local hashed = raw(probe[3], 0, vector)
    print(('ENTITY-MOTION|%s|%s|%s|%s|%s|%s|%s'):format(
        probe[1], type(named.x), type(named.y), type(named.z),
        type(hashed.x), type(hashed.y), type(hashed.z)))
end
print(('ENTITY-MOTION|speed|%g|%g'):format(
    GetEntitySpeed(0), raw(0x9E1E4798, 0, Citizen.ResultAsFloat())))
print('ENTITY-MOTION|done')
