local observed = {}
local probed = {}
RegisterNetEvent('coordinate_probe:report', function(stage, x, y, z)
    if observed[stage] or (stage ~= 1 and stage ~= 2) then return end
    local ped = GetPlayerPed(tostring(source))
    if not ped or ped == 0 then
        if not probed[stage] then print('COORDS-DIAGNOSTIC|missing-ped|' .. tostring(source)) end
        return
    end
    local position = GetEntityCoords(ped)
    local raw = Citizen.InvokeNative(0x1647F1CB, ped, Citizen.ResultAsVector())
    if math.abs(position.x - x) > 0.1 or math.abs(position.y - y) > 0.1 or math.abs(position.z - z) > 0.1 then
        if not probed[stage] then
            print(('COORDS-DIAGNOSTIC|drift|%d|%g|%g|%g|%g|%g|%g'):format(stage, x, y, z, position.x, position.y, position.z))
            probed[stage] = true
        end
        return
    end
    assert(raw.x == position.x and raw.y == position.y and raw.z == position.z)
    if stage == 2 then
        local model = GetEntityModel(ped)
        local population = GetEntityPopulationType(ped)
        local owner = NetworkGetFirstEntityOwner(ped)
        local invoke = Citizen.InvokeNative
        local integer = Citizen.ResultAsInteger()
        assert(model ~= 0 and model & 0xffffffff == GetHashKey('a_m_y_business_03') & 0xffffffff)
        assert(invoke(0xDAFCB3EC, ped, integer) == model)
        assert(population == 0 and invoke(0xFC30DDFF, ped, integer) == population)
        assert(owner == tonumber(source) and invoke(0x1E546224, ped, integer) == owner)
        print(('PROPERTIES-LIVE|%08x|%d|%s'):format(model & 0xffffffff, population, tostring(owner == tonumber(source))))
    end
    observed[stage] = true
    print(('COORDS-LIVE|position|%d|%d|%d|%d'):format(stage,
        math.floor(position.x + 0.5), math.floor(position.y + 0.5), math.floor(position.z + 0.5)))
    TriggerClientEvent('coordinate_probe:confirm', source, stage)
end)
