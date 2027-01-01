local invoke, integer = Citizen.InvokeNative, Citizen.ResultAsInteger()
local pack, type = msgpack.pack_args, type

local function deliver(event, x, y, z, radius, ...)
    local payload = pack(...)
    return invoke(0xbfed2e10, event, x, y, z, radius, payload, #payload, integer)
end

return function(event, x, ...)
    if type(x) == "vector3" then return deliver(event, x.x, x.y, x.z, ...) end
    return deliver(event, x, ...)
end
