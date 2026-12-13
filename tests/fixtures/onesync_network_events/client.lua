local event = ProbePrefix
local role, order = nil, 0
local regularValid, targetSeen = true, false

local function report(label, passed)
    ProbeRecord(label, passed)
    TriggerServerEvent(event .. 'ack', label, passed)
end

RegisterNetEvent(event .. 'target', function(index, data)
    targetSeen = true
    regularValid = regularValid and role == 'sender' and index == order + 1 and ProbeValid(data)
    order = index
    if role == 'observer' then report('regular-target-leaked', false) end
end)

RegisterNetEvent(event .. 'broadcast', function(data)
    local passed = ProbeValid(data) and regularValid
        and ((role == 'sender' and order == 3) or (role == 'observer' and not targetSeen))
    report('regular', passed)
end)

RegisterNetEvent(event .. 'latent-target', function(binary, data)
    report('latent-target', role == 'observer' and binary == ProbeBinary and ProbeValid(data))
end)

RegisterNetEvent(event .. 'latent-broadcast', function(binary, data)
    report('latent-broadcast', binary == ProbeBinary and ProbeValid(data))
end)

RegisterNetEvent(event .. 'start', function(value)
    if role then return end
    role = value
    if role ~= 'sender' then return end
    TriggerServerEvent(event .. 'private')
    for index = 1, 3 do
        TriggerServerEvent(event .. 'regular', index, ProbeData)
    end
    TriggerLatentServerEvent(event .. 'latent', 12000, ProbeBinary, ProbeData)
end)

RegisterNetEvent(event .. 'rate', function()
    if role ~= 'sender' then return end
    print('NETWORK-SENDER|begin|540')
    for _ = 1, 540 do TriggerServerEvent(event .. 'rate') end
    print('NETWORK-SENDER|queued|540')
end)

CreateThread(function()
    while not NetworkIsSessionStarted() do Wait(100) end
    for _ = 1, 60 do
        if role then return end
        TriggerServerEvent(event .. 'ready')
        Wait(1000)
    end
    ProbeRecord('ready-timeout', false)
end)
