local function report(stage, handle)
    print(('CHECK|%s|%d|%d|%d'):format(stage, GetNumPlayerIndices(),
        NetworkGetEntityOwner(handle), NetworkGetFirstEntityOwner(handle)))
end

RegisterNetEvent('owner_group:view', function(stage, id)
    if tonumber(source) ~= 1 then return end
    local handle = NetworkGetEntityFromNetworkId(id)
    assert(handle ~= 0 and DoesEntityExist(handle), 'missing group vehicle')
    report(stage, handle)
    if stage == 'final' and NetworkGetEntityOwner(handle) == 4 then
        DropPlayer('4', 'fixture handoff')
        SetTimeout(1500, function()
            report('survivor', handle)
            DeleteEntity(handle)
            print('CHECK|done')
        end)
    end
end)
