RegisterNetEvent('scopeBag:observe', function(owner)
    Wait(4500)
    TriggerServerEvent('scopeBag:report', GlobalState.probeControl, Player(owner).state.probeOwner, Player(owner).state.probeInitial)
end)

RegisterNetEvent('scopeBag:burst', function()
    for i = 1, 100 do
        LocalPlayer.state:set('probeBurst' .. i, i, true)
    end
end)

CreateThread(function()
    while not NetworkIsSessionStarted() or PlayerPedId() == 0 do Wait(100) end
    Wait(1500)
    TriggerServerEvent('scopeBag:ready')
end)
