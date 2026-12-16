local prefix = 'latent_queue_probe:'

local server = IsDuplicityVersion()
if server == true or server == 1 then
    local serial = 0
    local pending
    RegisterCommand('latent_queue_probe', function(invoker, args)
        if invoker ~= 0 then return end
        local player, count = tonumber(args[1]), tonumber(args[2])
        if not player or not GetPlayerName(player) or
            (count ~= 17 and count ~= 1024 and count ~= 1025) then
            print('Usage: latent_queue_probe <player ID> <17|1024|1025>')
            return
        end
        if pending then
            print('Wait for the current 60 second observation window to close')
            return
        end
        serial = serial + 1
        pending = { player = player, count = count, id = serial }
        SetTimeout(60000, function()
            if not pending.started then print('LATENT-QUEUE|no-client-response') end
            pending = nil
        end)
        TriggerClientEvent(prefix .. 'begin', player, serial, count)
    end, true)

    RegisterNetEvent(prefix .. 'ready', function(id)
        if not pending or pending.started or pending.id ~= id or
            pending.player ~= tonumber(source) then return end
        pending.started = true
        for index = 1, pending.count do
            TriggerLatentClientEvent(prefix .. 'item', pending.player, 10000000, id, index)
        end
        print(('LATENT-QUEUE|run=%d|submitted=%d'):format(id, pending.count))
    end)
    return
end

local active
RegisterNetEvent(prefix .. 'begin', function(id, count)
    local seen, duplicates, received = {}, 0, 0
    active = function(run, index)
        if run ~= id or not math.tointeger(index) or index < 1 or index > count then return end
        if seen[index] then
            duplicates = duplicates + 1
        else
            seen[index] = true
            received = received + 1
        end
    end
    SetTimeout(55000, function()
        active = nil
        local missing = {}
        for index = 1, count do
            if not seen[index] then missing[#missing + 1] = index end
            if #missing == 64 or (index == count and #missing > 0) then
                print(('LATENT-QUEUE|run=%d|missing=%s'):format(id, table.concat(missing, ',')))
                missing = {}
            end
        end
        print(('LATENT-QUEUE|run=%d|received=%d/%d|duplicates=%d'):format(id, received, count, duplicates))
    end)
    TriggerServerEvent(prefix .. 'ready', id)
end)

RegisterNetEvent(prefix .. 'item', function(id, index)
    if active then active(id, index) end
end)
