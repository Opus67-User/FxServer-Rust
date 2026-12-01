local values = table.pack(GetColshapeSphereData(0))
local fields = {}
for i = 1, values.n do
    local value = values[i]
    fields[i] = (math.type(value) or type(value)) .. ':' .. tostring(value)
end
print(('colshape-parity shared-registry %d %s'):format(values.n, table.concat(fields, '|')))
print('colshape-parity observer-complete 0')
