if GetConvarInt('fxserver_character_probe', 0) ~= 1 then return end
local stage = 0

AddEventHandler('esx:playerLoaded', function(src, player)
    if stage == 0 then
        stage = 1
        print('ESCHAR|login')
        CreateThread(function()
            local esx = exports.es_extended:getSharedObject()
            local current
            for i = 1, 150 do
                Wait(200)
                current = esx.GetPlayerFromId(src)
                if current and current.spawned then break end
            end
            assert(current and current.spawned, 'ESX spawn timeout')
            print('ESCHAR|spawn')
            current.setAccountMoney('bank', 8123, 'character probe')
            local id = current.getIdentifier()
            TriggerEvent('esx:playerLogout', src, function()
                CreateThread(function()
                    assert(not esx.GetPlayerFromId(src))
                    local accounts = MySQL.scalar.await('SELECT accounts FROM users WHERE identifier = ?', { id })
                    assert(json.decode(accounts).bank == 8123)
                    print('ESCHAR|saved')
                    stage = 2
                    TriggerClientEvent('esprobe:reload', src)
                end)
            end)
        end)
    elseif stage == 2 then
        assert(player.getAccount('bank').money == 8123)
        stage = 3
        print('ESCHAR|reload')
        print('ESCHAR|done')
    end
end)
