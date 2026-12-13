local function await(timeout, predicate)
    local limit = GetGameTimer() + timeout
    while not predicate() and GetGameTimer() < limit do
        Wait(50)
    end
    return predicate()
end

local function load(hash)
    RequestModel(hash)
    return await(20000, function() return HasModelLoaded(hash) end)
end

CreateThread(function()
    local model = joaat('walter')
    local player = PlayerId()
    local results = {}
    local function record(index, value)
        results[index] = value and '1' or '0'
        return value
    end

    local original
    local copy
    local ok = pcall(function()
        local spawned = await(45000, function()
            local ped = PlayerPedId()
            return NetworkIsPlayerActive(player) and DoesEntityExist(ped)
                and GetEntityModel(ped) == joaat('a_m_y_business_03')
                and HasCollisionLoadedAroundEntity(ped) and IsPlayerControlOn(player)
                and IsScreenFadedIn()
        end)
        if not record(1, spawned) then return end
        Wait(2000)
        if not record(2, IsModelInCdimage(model)) or not record(3, IsModelValid(model))
            or not record(4, IsModelAPed(model)) or not record(5, load(model)) then return end
        local low, high = GetModelDimensions(model)
        record(6, high.z > low.z)
        RequestCollisionForModel(model)
        await(3000, function() return HasCollisionForModelLoaded(model) end)
        local before = GetEntityModel(PlayerPedId())
        if not load(before) then return end
        original = before
        SetPlayerModel(player, model)
        if not record(7, await(5000, function()
            return DoesEntityExist(PlayerPedId()) and GetEntityModel(PlayerPedId()) == model
        end)) then return end
        Wait(500)
        local ped = PlayerPedId()
        record(8, IsEntityVisible(ped) and GetNumberOfPedDrawableVariations(ped, 0) > 0)
        copy = ClonePed(ped, false, false, true)
        Wait(300)
        if not record(9, DoesEntityExist(copy) and GetEntityModel(copy) == model) then return end
        record(10, IsEntityVisible(copy) and GetNumberOfPedDrawableVariations(copy, 0) > 0)
    end)
    if copy and DoesEntityExist(copy) then
        SetEntityAsMissionEntity(copy, true, true)
        DeleteEntity(copy)
        Wait(100)
        record(11, not DoesEntityExist(copy))
    end
    if original then
        SetPlayerModel(player, original)
        Wait(500)
        record(12, ok and GetEntityModel(PlayerPedId()) == original)
        SetModelAsNoLongerNeeded(original)
    end
    SetModelAsNoLongerNeeded(model)
    for i = 1, 12 do results[i] = results[i] or '0' end
    local bits = table.concat(results)
    print('ESCROW_CHECK result ' .. bits)
    TriggerServerEvent('escrow_check:result', bits)
end)
