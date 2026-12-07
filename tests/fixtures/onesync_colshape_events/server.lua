local shape = CreateColshapeSphere(225.0, -900.0, 30.0, 8.0)
local players, ready = {}, {}
local current, entering = 1, true

local function move()
    TriggerClientEvent("colshape_probe:move", players[current], entering)
end

RegisterNetEvent("colshape_probe:ready", function()
    local player = tonumber(source)
    if ready[player] or #players == 2 then
        return
    end
    ready[player] = true
    players[#players + 1] = player
    TriggerClientEvent("colshape_probe:move", player, false)
    print("COLSHAPE-PROBE|ready|" .. #players)
    if #players == 2 then
        CreateThread(function()
            Wait(2000)
            move()
        end)
    end
end)

local function observe(entity, event_shape, entered)
    if event_shape ~= shape or #players ~= 2 or current > 2 then
        return
    end
    local expected = GetPlayerPed(players[current])
    if expected == 0 or entity ~= expected or entered ~= entering then
        return
    end
    print(("COLSHAPE-PROBE|%d|%s"):format(current, entered and "enter" or "exit"))
    entering = not entering
    if not entered then
        current = current + 1
        if current == 3 then
            print("COLSHAPE-PROBE|complete")
            return
        end
    end
    move()
end

AddEventHandler("onColshapeEnter", function(entity, event_shape)
    observe(entity, event_shape, true)
end)

AddEventHandler("onColshapeExit", function(entity, event_shape)
    observe(entity, event_shape, false)
end)
