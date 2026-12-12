if GetConvar('txAdminServerMode', 'false') == 'true' then
    AddEventHandler('playerJoining', function()
        local id = tonumber(source)
        if not id or id <= 0 then return end
        local name = GetPlayerName(id)
        if not name then return end
        PrintStructuredTrace(('{"type":"txAdminPlayerlistEvent","event":"playerJoining","id":%d,"player":{"name":%s,"ids":[],"hwids":[]}}'):format(id, json.encode(name)))
    end)

    AddEventHandler('playerDropped', function(reason, resource, category)
        local id = tonumber(source)
        if not id or id <= 0 then return end
        PrintStructuredTrace(json.encode({
            type = 'txAdminPlayerlistEvent',
            event = 'playerDropped',
            id = id,
            reason = reason,
            resource = resource,
            category = category
        }))
    end)

    CreateThread(function()
        while true do
            PrintStructuredTrace('{"type":"txAdminHeartBeat"}')
            Wait(3000)
        end
    end)
end
