AddEventHandler('playerSpawned', function(spawn)
    CreateThread(function()
        local expected = vector3(spawn.x, spawn.y, spawn.z)
        for attempt = 1, 120 do
            Wait(250)
            local ped = PlayerPedId()
            if DoesEntityExist(ped) and IsEntityVisible(ped) and not IsEntityDead(ped)
                and IsPlayerControlOn(PlayerId()) and IsScreenFadedIn() and HasCollisionLoadedAroundEntity(ped) then
                local distance = #(GetEntityCoords(ped) - expected)
                if distance < 5.0 then
                    print(('FXBASE_SPAWN_OK id=%d distance=%.2f'):format(GetPlayerServerId(PlayerId()), distance))
                    return
                end
            end
        end
        print('FXBASE_SPAWN_TIMEOUT')
    end)
end)
