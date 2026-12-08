local function record(label, target, ...)
    local result = table.pack(target(...))
    local value = result[1]
    print(('PED-ANIMATION|%s|%d|%s|%s'):format(label, result.n, type(value), tostring(value)))
end

record('invalid.named', TaskPlayAnim, 0)
record('invalid.hash', Citizen.InvokeNative, 0x3ddeb0e6, 0, nil)
print('PED-ANIMATION|ready')

RegisterNetEvent('ped_animation:probe', function(object)
    local limit = GetGameTimer() + 1500
    local ped = NetworkGetEntityFromNetworkId(object)
    while ped == 0 and GetGameTimer() < limit do
        Wait(0)
        ped = NetworkGetEntityFromNetworkId(object)
    end
    if ped == 0 then return end
    record('basic.named', TaskPlayAnim, ped, 'anim\0suffix', 'clip', 1.5, -2.25, -1, 49, 0.75, true, false, 3)
    record('basic.hash', Citizen.InvokeNative, 0x5ab552c6, ped, '22', 'clip', 1.5, -2.25, -1, 49, 0.75, true, false, 3)
    record('advanced.named', TaskPlayAnimAdvanced, ped, 'adv', string.char(255) .. 'clip', 1.25, -2.0, 3.5, 4.0, -5.0, 6.5, 7.0, -8.0, -250, 513, 0.125, 21, 22)
    record('advanced.hash', Citizen.InvokeNative, 0x3ddeb0e6, ped, 'adv', 'raw', 1.25, -2.0, 3.5, 4.0, -5.0, 6.5, 7.0, -8.0, -250, 513, 0.125, 21, 22)
    record('empty.named', TaskPlayAnim, ped, '', '')
    SetTimeout(20, function()
        TaskPlayAnim(ped, false, 'clip')
    end)
    SetTimeout(40, function()
        Citizen.InvokeNative(0x3ddeb0e6, ped, 'adv', nil)
    end)
    SetTimeout(120, function()
        print('PED-ANIMATION|done')
    end)
end)
