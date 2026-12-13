local entries = {}

local function remove(entry)
    if entry and entry.blip and DoesBlipExist(entry.blip) then
        RemoveBlip(entry.blip)
    end
end

local function attach(entry)
    if not NetworkDoesEntityExistWithNetworkId(entry.net) then return end
    local entity = NetworkGetEntityFromNetworkId(entry.net)
    if entity ~= 0 and DoesEntityExist(entity) then
        entry.blip = AddBlipForEntity(entity)
        if entry.sprite then SetBlipSprite(entry.blip, entry.sprite) end
    end
end

RegisterNetEvent('rust_blips:apply', function(token, operation, value)
    if tonumber(source) ~= 65535 then return end
    local entry = entries[token]
    if operation == 'remove' then
        entries[token] = nil
        remove(entry)
    elseif operation == 'sprite' then
        if entry then
            entry.sprite = value
            if entry.blip then SetBlipSprite(entry.blip, value) end
        end
    elseif not entry then
        entry = {}
        if operation == 'coord' then
            entry.blip = AddBlipForCoord(table.unpack(value))
        elseif operation == 'area' then
            entry.blip = AddBlipForArea(table.unpack(value))
        elseif operation == 'radius' then
            entry.blip = AddBlipForRadius(table.unpack(value))
        elseif operation == 'entity' then
            entry.net = value
            attach(entry)
        else
            return
        end
        entries[token] = entry
    end
end)

CreateThread(function()
    TriggerServerEvent('rust_blips:ready')
    while true do
        Wait(500)
        for _, entry in pairs(entries) do
            if entry.net and (not entry.blip or not DoesBlipExist(entry.blip)) then
                attach(entry)
            end
        end
    end
end)

AddEventHandler('onClientResourceStop', function(name)
    if name == GetCurrentResourceName() then
        for _, entry in pairs(entries) do remove(entry) end
    end
end)
