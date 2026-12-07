local raw = Citizen.InvokeNative
local named = GetEntityRotation(0)
local hashed = raw(0x8FF45B04, 0, Citizen.ResultAsVector())
print(('ENTITY-ORIENTATION|rotation|%s|%s|%s|%s|%s|%s'):format(
    type(named.x), type(named.y), type(named.z), type(hashed.x), type(hashed.y), type(hashed.z)))
local float = Citizen.ResultAsFloat()
print(('ENTITY-ORIENTATION|heading|%g|%g'):format(GetEntityHeading(0), raw(0x972CC383, 0, float)))
print(('ENTITY-ORIENTATION|desired-heading|%g|%g'):format(GetPedDesiredHeading(0), raw(0xC182F76E, 0, float)))
print('ENTITY-ORIENTATION|done')
