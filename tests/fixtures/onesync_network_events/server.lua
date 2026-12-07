local event = ProbePrefix
local players, ready = {}, {}
local pending, reported = {}, {}
local order, privateCalls, rateAccepted = 0, 0, 0
local sender, observer

AddEventHandler(event .. 'private', function()
    privateCalls = privateCalls + 1
end)
TriggerEvent(event .. 'private')

local function publish(case, passed)
    ProbeRecord(case, passed)
end

RegisterNetEvent(event .. 'ready', function()
    local player = tonumber(source)
    if sender or not player or players[player] then return end
    ready[#ready + 1] = player
    players[player] = true
    if #ready ~= 2 then return end
    sender, observer = ready[1], ready[2]
    TriggerClientEvent(event .. 'start', sender, 'sender')
    TriggerClientEvent(event .. 'start', observer, 'observer')
end)

RegisterNetEvent(event .. 'regular', function(index, data)
    if tonumber(source) ~= sender then
        publish('regular-unexpected-sender', false)
        return
    end
    local expected = order + 1
    order = index
    publish('regular-' .. tostring(index), index == expected and ProbeValid(data))
    TriggerClientEvent(event .. 'target', sender, index, data)
    if index == 3 then
        publish('registration', privateCalls == 1)
        TriggerClientEvent(event .. 'broadcast', -1, data)
    end
end)

RegisterNetEvent(event .. 'latent', function(binary, data)
    if tonumber(source) ~= sender then
        publish('latent-unexpected-sender', false)
        return
    end
    publish('latent-upload', binary == ProbeBinary and ProbeValid(data))
    TriggerLatentClientEvent(event .. 'latent-target', observer, 12000, binary, data)
    TriggerLatentClientEvent(event .. 'latent-broadcast', -1, 12000, binary, data)
end)

RegisterNetEvent(event .. 'ack', function(label, passed)
    local player = tonumber(source)
    local role = player == sender and 'sender' or player == observer and 'observer'
    if role and (label == 'regular' or label == 'latent-target' or label == 'latent-broadcast') then
        local key = label .. '-' .. role
        if not pending[key] then
            pending[key] = true
            publish(key, passed == true)
        else
            publish('duplicate-' .. key, false)
        end
    end
    if pending['regular-sender'] and pending['regular-observer']
        and pending['latent-target-observer'] and pending['latent-broadcast-sender']
        and pending['latent-broadcast-observer'] and not reported.complete then
        reported.complete = true
        publish('complete', true)
    end
end)

RegisterNetEvent(event .. 'rate', function()
    if tonumber(source) == sender then rateAccepted = rateAccepted + 1 end
end)

RegisterCommand('network_probe_rate', function(invoker)
    if invoker ~= 0 or not reported.complete or reported.rate then return end
    reported.rate = true
    TriggerClientEvent(event .. 'rate', sender)
    SetTimeout(5000, function()
        print(('NETWORK-PROBE|rate-accepted|%d'):format(rateAccepted))
    end)
end, true)

AddEventHandler('playerDropped', function(reason)
    if tonumber(source) == sender and reported.rate then
        print(('NETWORK-PROBE|rate-disconnect|%s'):format(reason))
    end
end)

print('NETWORK-PROBE|ready|true')
