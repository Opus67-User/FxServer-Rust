local raw = Citizen.InvokeNative
local integer = Citizen.ResultAsInteger()
for _, property in ipairs({
    {'model', GetEntityModel, 0xDAFCB3EC},
    {'population', GetEntityPopulationType, 0xFC30DDFF},
    {'first-owner', NetworkGetFirstEntityOwner, 0x1E546224},
}) do
    print(('ENTITY-PROPERTIES|%s|%s|%s'):format(
        property[1], tostring(property[2](0)), tostring(raw(property[3], 0, integer))))
end
print('ENTITY-PROPERTIES|done')
