local changes = {}
AddStateBagChangeHandler('', 'global', function(_, key, value)
    changes[key] = changes[key] or {}
    table.insert(changes[key], tostring(value))
end)

local function await(timeout, predicate)
    local deadline = GetGameTimer() + timeout
    repeat
        local result = predicate()
        if result then return result end
        Wait(20)
    until GetGameTimer() >= deadline
end

local function resolve(id)
    if NetworkDoesEntityExistWithNetworkId(id) then
        local entity = NetworkGetEntityFromNetworkId(id)
        if DoesEntityExist(entity) then return entity end
    end
end

local function loaded(name)
    local model = GetHashKey(name)
    RequestModel(model)
    await(10000, function() return HasModelLoaded(model) end)
    return model
end

local actions = {}

function actions.create(kind)
    local coords = GetEntityCoords(PlayerPedId())
    local entity
    if kind == 'ped' then
        entity = CreatePed(4, loaded('a_m_y_business_01'), coords.x + 3.0, coords.y, coords.z, 0.0, true, true)
        SetBlockingOfNonTemporaryEvents(entity, true)
        FreezeEntityPosition(entity, true)
    else
        entity = CreateVehicle(loaded('blista'), coords.x, coords.y + 6.0, coords.z, 0.0, true, true)
    end
    local id = NetworkGetNetworkIdFromEntity(entity)
    SetNetworkIdCanMigrate(id, true)
    return id
end

function actions.armour(id, value)
    SetPedArmour(id and resolve(id) or PlayerPedId(), value)
end

function actions.health(id, value)
    SetEntityHealth(id and resolve(id) or PlayerPedId(), value)
end

function actions.shoot(id)
    local own = PlayerPedId()
    NetworkSetFriendlyFireOption(true)
    SetCanAttackFriendly(own, true, false)
    local target = await(5000, function() return resolve(id) end)
    if not target then return 'missing' end
    local weapon = GetHashKey('WEAPON_PISTOL')
    GiveWeaponToPed(own, weapon, 50, false, true)
    RequestWeaponAsset(weapon, 31, 0)
    await(5000, function() return HasWeaponAssetLoaded(weapon) end)
    for _ = 1, 12 do
        local goal = GetPedBoneCoords(target, 24818, 0.0, 0.0, 0.0)
        ShootSingleBulletBetweenCoords(goal.x, goal.y + 1.5, goal.z, goal.x, goal.y, goal.z,
            60, true, weapon, own, true, false, 1000.0)
        Wait(250)
        if IsEntityDead(target) then break end
    end
    return tostring(not not IsEntityDead(target))
end

function actions.friendly()
    NetworkSetFriendlyFireOption(true)
    SetCanAttackFriendly(PlayerPedId(), true, false)
    SetEntityInvincible(PlayerPedId(), false)
end

function actions.dead(id)
    local ped = id and resolve(id) or PlayerPedId()
    return ped and tostring(not not IsEntityDead(ped)) .. '/' .. GetEntityHealth(ped) or 'missing'
end

function actions.take(id)
    local entity = await(5000, function() return resolve(id) end)
    if not entity then return 'missing' end
    return tostring(not not await(5000, function()
        NetworkRequestControlOfEntity(entity)
        return NetworkHasControlOfEntity(entity)
    end))
end

function actions.move(x, y, z)
    RequestCollisionAtCoord(x, y, z)
    FreezeEntityPosition(PlayerPedId(), true)
    SetEntityCoordsNoOffset(PlayerPedId(), x, y, z, false, false, false)
end

function actions.seen(id)
    local entity = await(8000, function() return resolve(id) end)
    return entity and ('owner=%d'):format(GetPlayerServerId(NetworkGetEntityOwner(entity))) or 'absent'
end

function actions.bag(key)
    return ('%s [%s]'):format(tostring(GlobalState[key]), table.concat(changes[key] or {}, ','))
end

function actions.blips(sprite)
    local count, blip = 0, GetFirstBlipInfoId(sprite)
    while DoesBlipExist(blip) do
        count = count + 1
        blip = GetNextBlipInfoId(sprite)
    end
    return count
end

RegisterNetEvent('live:do', function(sequence, name, ...)
    TriggerServerEvent('live:done', sequence, actions[name](...))
end)

CreateThread(function()
    while not IsScreenFadedIn() or not IsPlayerControlOn(PlayerId()) do Wait(300) end
    Wait(4000)
    TriggerServerEvent('live:ready')
end)
