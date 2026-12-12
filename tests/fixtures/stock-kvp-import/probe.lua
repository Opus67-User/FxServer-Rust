local name = GetCurrentResourceName()
if GetConvar('kvp_import_seed', '') == '1' then
    SetResourceKvp('probe:text', name)
    SetResourceKvp('probe:bytes', string.char(128, 255))
    SetResourceKvpInt('probe:int', -321)
    SetResourceKvpFloat('probe:float', 1.25)
    FlushResourceKvp()
end
local keys = {}
local handle = StartFindKvp('probe:')
while handle ~= -1 do
    local key = FindKvp(handle)
    if not key then break end
    keys[#keys + 1] = key
end
if handle ~= -1 then EndFindKvp(handle) end
local binary = GetResourceKvpString('probe:bytes')
print(('KVP-IMPORT|%s|%s|%d,%d|%d|%.2f|%s|END'):format(
    name, GetResourceKvpString('probe:text'), binary:byte(1), binary:byte(2),
    GetResourceKvpInt('probe:int'), GetResourceKvpFloat('probe:float'), table.concat(keys, ',')))
