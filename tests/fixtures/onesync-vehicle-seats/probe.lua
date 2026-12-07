local integer = Citizen.ResultAsInteger()
local raw = Citizen.InvokeNative
print(('SEAT-PROBE|player|%s|%s'):format(tostring(IsPedAPlayer(0)), tostring(raw(0x404794CA, 0, integer))))
print(('SEAT-PROBE|vehicle|%d|%d|%d'):format(GetVehiclePedIsIn(0, false), GetVehiclePedIsIn(0, true), raw(0xAFE92319, 0, false, integer)))
print(('SEAT-PROBE|current|%d|%d'):format(GetPedInVehicleSeat(0, -1), raw(0x388FDE9A, 0, -1, integer)))
print(('SEAT-PROBE|last|%d|%d'):format(GetLastPedInVehicleSeat(0, -1), raw(0xF7C6792D, 0, -1, integer)))
print('SEAT-PROBE|done')
