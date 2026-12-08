local inside = vector3(225.0, -900.0, 30.0)
local outside = vector3(260.0, -900.0, 30.0)

RegisterNetEvent("colshape_probe:move", function(entering)
    local destination = entering and inside or outside
    local ped = PlayerPedId()
    RequestCollisionAtCoord(destination.x, destination.y, destination.z)
    SetEntityCoordsNoOffset(ped, destination.x, destination.y, destination.z, false, false, true)
    FreezeEntityPosition(ped, true)
end)

CreateThread(function()
    while not NetworkIsPlayerActive(PlayerId()) or IsEntityDead(PlayerPedId()) do
        Wait(250)
    end
    TriggerServerEvent("colshape_probe:ready")
end)
