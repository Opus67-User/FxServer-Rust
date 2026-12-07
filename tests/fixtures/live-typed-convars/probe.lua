local marker = Citizen.ResultAsInteger()

local function bits(value)
    return ('%08x'):format(string.unpack('<I4', string.pack('<f', value)))
end

local function hex(value)
    return value:gsub('.', function(byte) return ('%02x'):format(byte:byte()) end)
end

RegisterCommand('typed_convar_read', function(_, args)
    local name = args[2]
    local text = GetConvar(name, 'fallback')
    local number = GetConvarInt(name, -77)
    local flag = GetConvarBool(name, false)
    local float = GetConvarFloat(name, -42.125)
    local raw = Citizen.InvokeNative(0x009E666D, name, -42.125, marker)
    local hash_int = Citizen.InvokeNative(0x935C0AB2, name, -77, marker)
    print(('TYPED-LIVE|%s|%s|%d|%s:%s|%s|%08x|%d'):format(
        args[1], hex(text), number, type(flag), tostring(flag), bits(float), raw & 0xffffffff, hash_int))
end, true)
