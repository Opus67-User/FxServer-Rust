local raw = Citizen.InvokeNative
local integer, float = Citizen.ResultAsInteger(), Citizen.ResultAsFloat()
local initial = Citizen.PointerValueIntInitialized

local function value(label, named, hashed)
    print(('DETAIL-PROBE|%s|%s:%s|%s:%s'):format(label, type(named), tostring(named), type(hashed), tostring(hashed)))
end

value('ownership', HasVehicleBeenOwnedByPlayer(0), raw(0xE4E83A5B, 0, integer))
value('repairs', GetVehicleTotalRepairs(0), raw(0x9963D5F9, 0, integer))
value('steering', GetVehicleSteeringAngle(0), raw(0x1382FCEA, 0, float))
local r, g, b = GetVehicleNeonColour(0)
local rr, rg, rb = raw(0xD9319DCB, 0, initial(11), initial(12), initial(13))
print(('DETAIL-PROBE|neon|%d|%d|%d|%d|%d|%d'):format(r, g, b, rr, rg, rb))
print('DETAIL-PROBE|done')
