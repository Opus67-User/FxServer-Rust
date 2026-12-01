local payload = string.char(0xc0)
FormatStackObservation('raw-scalar', Citizen.InvokeNative(0xd70c3bca, payload, #payload, Citizen.ResultAsString()))
print('format-stack-parity complete')
