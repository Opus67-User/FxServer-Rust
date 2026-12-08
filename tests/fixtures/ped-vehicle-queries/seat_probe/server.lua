local function probe(case_name, ...)
    print(("PED-VEHICLE-QUERY|%s|%d|%s|%s"):format(
        case_name, select("#", ...), type((...)), tostring((...))))
end

probe("seat-zero", GetSeatPedIsUsing(0))
probe("seat-hash-zero", Citizen.InvokeNative(0x57b78c17, 0))
probe("seat-hash-int-zero", Citizen.InvokeNative(0x57b78c17, 0, Citizen.ResultAsInteger()))
probe("any-zero", IsPedInAnyVehicle(0))
probe("any-hash-zero", Citizen.InvokeNative(0x3b0171ee, 0))
probe("in-zero", IsPedInVehicle(0, 0))
probe("in-hash-zero", Citizen.InvokeNative(0x7da6bc83, 0, 0))
print("PED-VEHICLE-QUERY|done")
