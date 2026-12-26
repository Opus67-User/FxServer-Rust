local start, heading, pitch, yaw, camera, vehicle, appearance

local function remotePed(other)
    local peer = GetPlayerFromServerId(other)
    local ped = peer ~= -1 and NetworkIsPlayerActive(peer) and GetPlayerPed(peer) or 0
    if ped ~= 0 and DoesEntityExist(ped) then return ped, peer end
end

local function watchAppearance(other, sample)
    CreateThread(function()
        local first
        while appearance == sample do
            local ped, peer = remotePed(other)
            if ped and IsEntityVisible(ped) and not NetworkIsEntityFading(ped) and not NetworkIsPlayerFading(peer) then
                local alpha = GetEntityAlpha(ped)
                if alpha > 0 then
                    local now = GetGameTimer()
                    if not first then first, sample.alpha = now, alpha end
                    if alpha == 255 then
                        sample.delay = now - first
                        return
                    end
                end
            end
            Wait(0)
        end
    end)
end

local function placeCar(ped, x, y, z, facing)
    if not vehicle then
        local model = GetHashKey('adder')
        RequestModel(model)
        for i = 1, 150 do
            if HasModelLoaded(model) or not start then break end
            Wait(20)
        end
        if start and HasModelLoaded(model) then
            vehicle = CreateVehicle(model, x, y, z, facing, true, true)
        end
        SetModelAsNoLongerNeeded(model)
        if not start then return end
        assert(vehicle and DoesEntityExist(vehicle), 'failed to spawn test car')
        FreezeEntityPosition(vehicle, true)
        SetPedIntoVehicle(ped, vehicle, -1)
    end
    SetEntityCoordsNoOffset(vehicle, x, y, z, false, false, false)
    SetEntityHeading(vehicle, facing)
end

RegisterNetEvent('fogProbe:move', function(point, target, returning)
    if tonumber(source) ~= 65535 then return end
    appearance = returning and {} or nil
    if appearance then watchAppearance(returning, appearance) end
    local x, y, z, angle, facing = table.unpack(point)
    local ped = PlayerPedId()
    if not start then
        start = GetEntityCoords(ped)
        heading = GetEntityHeading(ped)
        pitch = GetGameplayCamRelativePitch()
        yaw = GetGameplayCamRelativeHeading()
    end
    RequestCollisionAtCoord(x, y, z)
    if not vehicle then
        FreezeEntityPosition(ped, true)
        SetEntityCoordsNoOffset(ped, x, y, z, false, false, false)
    end
    if target then
        if facing then placeCar(ped, x, y, z, facing) end
        if not start then return end
        if not camera then camera = CreateCam('DEFAULT_SCRIPTED_CAMERA', true) end
        SetCamCoord(camera, x, y, z + angle)
        PointCamAtCoord(camera, target[1], target[2], target[3] + 0.6)
        RenderScriptCams(true, false, 0, true, true)
    elseif angle then
        SetEntityHeading(ped, angle)
        SetGameplayCamRelativeHeading(0.0)
        SetGameplayCamRelativePitch(0.0, 1.0)
    end
end)

local function sample(other, object, carId)
    local ped = remotePed(other)
    local present = ped ~= nil
    local streamed = NetworkDoesEntityExistWithNetworkId(object)
    local car = carId > 0 and NetworkDoesEntityExistWithNetworkId(carId)
        and NetworkGetEntityFromNetworkId(carId) or 0
    local seated = car ~= 0 and present and GetPedInVehicleSeat(car, -1) == ped
    return present, streamed, car, seated
end

RegisterNetEvent('fogProbe:check', function(token, stage, other, object, carId)
    if tonumber(source) ~= 65535 then return end
    local present, streamed, cars, seated = 0, 0, 0, 0
    print(('FOG|%s|camera=%s'):format(stage, GetFinalRenderedCamCoord()))
    for i = 1, 10 do
        local seen, found, car, driver = sample(other, object, carId)
        if seen then present = present + 1 end
        if found then streamed = streamed + 1 end
        if car ~= 0 then cars = cars + 1 end
        if driver then seated = seated + 1 end
        Wait(100)
    end
    print(('FOG|%s|ped=%d|object=%d|car=%d|seated=%d'):format(stage, present, streamed, cars, seated))
    TriggerServerEvent('fogProbe:result', token, present, streamed, cars, seated,
        appearance and appearance.alpha, appearance and appearance.delay)
end)

RegisterNetEvent('fogProbe:track', function(token, other, object, carId)
    if tonumber(source) ~= 65535 then return end
    local begin, frames, drops, first, last = GetGameTimer(), 0, 0
    repeat
        local seen, found, car, driver = sample(other, object, carId)
        frames = frames + 1
        if seen and found and driver then
            last = GetEntityCoords(car).y
            first = first or last
        else
            drops = drops + 1
        end
        Wait(0)
    until GetGameTimer() - begin >= 2000 or not start
    TriggerServerEvent('fogProbe:motion', token, frames, drops, first and last - first or 0)
end)

RegisterNetEvent('fogProbe:drive', function(travel, target)
    if tonumber(source) ~= 65535 or not vehicle then return end
    local origin = GetEntityCoords(vehicle)
    Wait(250)
    local begin = GetGameTimer()
    while vehicle and camera do
        local progress = math.min((GetGameTimer() - begin) / 1000, 1)
        local y = origin.y + travel * progress
        SetEntityCoordsNoOffset(vehicle, origin.x, y, origin.z, false, false, false)
        SetCamCoord(camera, origin.x, y, origin.z + 1.2)
        PointCamAtCoord(camera, target[1], target[2] + (target[5] and travel * progress or 0), target[3] + 0.6)
        if progress == 1 then break end
        Wait(0)
    end
end)

RegisterNetEvent('fogProbe:push', function(point)
    if tonumber(source) ~= 65535 then return end
    local x, y, z = table.unpack(point)
    local cabin = 0
    local limit = GetGameTimer() + 1500
    while cabin == 0 and GetGameTimer() < limit do
        cabin = GetClosestObjectOfType(x, y, z, 2.0, GetHashKey('prop_portaloo_01a'), false, false, false)
        Wait(0)
    end
    print(('FOG|push|object=%s|networked=%s'):format(cabin, cabin ~= 0 and NetworkGetEntityIsNetworked(cabin)))
    if cabin == 0 then return end
    FreezeEntityPosition(cabin, false)
    ActivatePhysics(cabin)
    for i = 1, 60 do
        ApplyForceToEntityCenterOfMass(cabin, 0, 40.0, 0.0, 5.0, false, false, true, false)
        Wait(25)
    end
    print(('FOG|pushed|position=%s|networked=%s'):format(GetEntityCoords(cabin), NetworkGetEntityIsNetworked(cabin)))
end)

local function restore()
    appearance = nil
    if not start then return end
    if camera then
        RenderScriptCams(false, false, 0, true, true)
        DestroyCam(camera, false)
        camera = nil
    end
    if vehicle then
        if DoesEntityExist(vehicle) then DeleteEntity(vehicle) end
        vehicle = nil
    end
    local ped = PlayerPedId()
    SetEntityCoordsNoOffset(ped, start.x, start.y, start.z, false, false, false)
    SetEntityHeading(ped, heading)
    SetGameplayCamRelativeHeading(yaw)
    SetGameplayCamRelativePitch(pitch, 1.0)
    FreezeEntityPosition(ped, false)
    start = nil
end

RegisterNetEvent('fogProbe:restore', function()
    if tonumber(source) == 65535 then restore() end
end)
AddEventHandler('onClientResourceStop', function(name)
    if name == GetCurrentResourceName() then restore() end
end)
