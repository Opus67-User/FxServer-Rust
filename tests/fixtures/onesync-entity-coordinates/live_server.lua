local observed = {}
RegisterNetEvent('coordinate_probe:report', function(stage, x, y, z)
    if observed[stage] or (stage ~= 1 and stage ~= 2) then return end
    local ped = GetPlayerPed(tostring(source))
    if not ped or ped == 0 then return end
    local position = GetEntityCoords(ped)
    local raw = Citizen.InvokeNative(0x1647F1CB, ped, Citizen.ResultAsVector())
    if math.abs(position.x - x) > 0.1 or math.abs(position.y - y) > 0.1 or math.abs(position.z - z) > 0.1 then
        return
    end
    assert(raw.x == position.x and raw.y == position.y and raw.z == position.z)
    observed[stage] = true
    print(('COORDS-LIVE|position|%d|%d|%d|%d'):format(stage,
        math.floor(position.x + 0.5), math.floor(position.y + 0.5), math.floor(position.z + 0.5)))
    TriggerClientEvent('coordinate_probe:confirm', source, stage)
end)
