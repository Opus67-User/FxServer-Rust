local dict = 'anim@mp_player_intcelebrationmale@salute'
local tasks = {
    ['coord-task'] = 'SHOOT_AT_COORD',
    ['entity-task'] = 'SHOOT_AT_ENTITY',
    ['vehicle-task'] = 'DRIVE_BY'
}

local function marker(x)
    local handle, seen = GetFirstBlipInfoId(280), {}
    while DoesBlipExist(handle) and not seen[handle] do
        if #(GetBlipCoords(handle) - vector3(x, -955.0, 30.0)) < 0.5 then return true end
        seen[handle] = true
        handle = GetNextBlipInfoId(280)
    end
    return false
end

local function sample(stage, a, b, c)
    local id = GetPlayerFromServerId(1)
    if id == -1 then return 'missing' end
    local p = GetPlayerPed(id)
    local item = GetHashKey('WEAPON_PISTOL')
    if stage == 'model' then
        return GetEntityModel(p) == GetHashKey('mp_m_freemode_01')
    elseif stage == 'base' then
        return GetPedDrawableVariation(p, 2), HasPedHeadBlendFinished(p)
    elseif stage == 'style' then
        local ok, overlay, kind, color = GetPedHeadOverlayData(p, 1)
        return GetPedDrawableVariation(p, 2), GetPedPropIndex(p, 0), GetPedEyeColor(p),
            math.floor(GetPedFaceFeature(p, 7) * 10 + 0.5), GetPedHairColor(p),
            GetPedHairHighlightColor(p), ok, overlay, kind, color, #GetPedDecorations(p), GetPedResetFlag(p, 32)
    elseif stage == 'wanted' then
        return GetPedPropIndex(p, 0), GetPlayerWantedLevel(id)
    elseif stage == 'random' then
        local drawable, prop = GetPedDrawableVariation(p, 2), GetPedPropIndex(p, 0)
        return drawable >= 0 and drawable < GetNumberOfPedDrawableVariations(p, 2),
            prop >= -1 and prop < GetNumberOfPedPropDrawableVariations(p, 0), GetPlayerWantedLevel(id)
    elseif stage == 'markers' or stage == 'removed' then
        return marker(215.0), marker(220.0)
    elseif stage == 'any' then
        return #(GetEntityCoords(p) - vector3(204.0, -942.0, 30.7)) < 2
    elseif stage == 'advanced' or stage == 'secondary' or stage == 'immediate' then
        return IsEntityPlayingAnim(p, dict, 'salute', 3)
    elseif stage == 'fall' then
        return IsPedRagdoll(p)
    elseif stage == 'inventory' or stage == 'component' or stage == 'item' or stage == 'empty' then
        return HasPedGotWeapon(p, item, false), GetSelectedPedWeapon(p) == item,
            GetAmmoInPedWeapon(p, item), HasPedGotWeaponComponent(p, item, GetHashKey('COMPONENT_PISTOL_CLIP_02'))
    end
    if not NetworkDoesEntityExistWithNetworkId(a) then return 'missing' end
    local e = NetToEnt(a)
    if stage == 'actor' then
        return IsEntityAPed(e), GetEntityModel(e) == GetHashKey('a_m_y_business_03')
    elseif stage == 'objects' then
        return IsEntityAnObject(e), NetworkDoesEntityExistWithNetworkId(b), IsEntityPositionFrozen(e),
            math.abs(GetEntityRotation(e, 2).z - 62) < 2
    elseif stage == 'velocity' or stage == 'force' then
        return GetEntityCoords(e).z > 32
    elseif stage == 'vehicle' then
        return GetVehicleColourCombination(e), IsVehicleAlarmSet(e), IsVehicleDoorDamaged(e, 4),
            b ~= 0 and NetworkDoesEntityExistWithNetworkId(b) and GetPedInVehicleSeat(e, 0) == NetToPed(b), IsEntityAPed(NetToPed(c))
    elseif stage == 'enter' then
        return GetPedInVehicleSeat(e, -1) == p
    elseif stage == 'everyone' then
        return IsVehicleSeatFree(e, -1), IsVehicleSeatFree(e, 0)
    elseif stage == 'approach' then
        return #(GetEntityCoords(p) - GetEntityCoords(e)) < 2
    elseif stage == 'combat' then
        return IsPedInCombat(e, p)
    elseif stage == 'flee' then
        return IsPedFleeing(e)
    elseif tasks[stage] then
        return GetScriptTaskStatus(e, GetHashKey('SCRIPT_TASK_' .. tasks[stage]))
    end
    error(stage)
end

RegisterNetEvent('extra:inspect', function(stage, delay, ...)
    if stage == 'fall' or stage == 'force' or stage == 'velocity' then
        local limit = GetGameTimer() + 2000
        local observed = false
        repeat
            local value = sample(stage, ...)
            if value == true or value == 1 then observed = true end
            Wait(0)
        until GetGameTimer() >= limit
        TriggerServerEvent('extra:report', stage, tostring(observed))
        return
    end
    Wait(delay)
    local results = table.pack(pcall(sample, stage, ...))
    if not results[1] then print(results[2]) end
    for i = 2, results.n do results[i] = tostring(results[i]) end
    TriggerServerEvent('extra:report', stage, results[1] and table.concat(results, ',', 2, results.n) or 'error')
end)

CreateThread(function()
    while not NetworkIsSessionStarted() or PlayerPedId() == 0 do Wait(100) end
    RequestAnimDict(dict)
    RequestModel(GetHashKey('mp_m_freemode_01'))
    RequestModel(GetHashKey('a_m_y_business_03'))
    Wait(6500)
    TriggerServerEvent('extra:ready')
end)
