local raw = Citizen.InvokeNative
local integer = Citizen.ResultAsInteger()
local float = Citizen.ResultAsFloat()
local queries = {
    {'pitch', GetHeliPitchControl, 0x1944AC95, float},
    {'roll', GetHeliRollControl, 0x12948DE9, float},
    {'throttle', GetHeliThrottleControl, 0x8E86238D, float},
    {'yaw', GetHeliYawControl, 0x8FDC0768, float},
    {'gear', GetLandingGearState, 0xA6F02670, integer},
    {'thruster_side', GetThrusterSideRcsThrottle, 0x1C939E87, float},
    {'thruster_throttle', GetThrusterThrottle, 0x94E24C96, float},
    {'flight_nozzle', GetVehicleFlightNozzlePosition, 0xAD40AD55, float},
}

local function value(result)
    if math.type(result) == 'float' then
        return ('float:%.8f'):format(result)
    end
    return (math.type(result) or type(result)) .. ':' .. tostring(result)
end

local function observe(phase, entity)
    for _, query in ipairs(queries) do
        local name, named, hash, marker = table.unpack(query)
        local namedResult = table.pack(named(entity))
        local hashedResult = table.pack(raw(hash, entity, marker))
        print(('AIRCRAFT-CONTROL|%s|%s|%d|%s|%d|%s'):format(phase, name,
            namedResult.n, value(namedResult[1]), hashedResult.n, value(hashedResult[1])))
    end
    print('AIRCRAFT-CONTROL|' .. phase .. '|done')
end

AddEventHandler('entityCreated', function(entity)
    local model = GetEntityModel(entity)
    if model == GetHashKey('buzzard') or model == GetHashKey('lazer') then
        SetEntityOrphanMode(entity, 2)
    end
end)

RegisterNetEvent('aircraft_controls:probe')
AddEventHandler('aircraft_controls:probe', function(networkId, phase)
    local entity = NetworkGetEntityFromNetworkId(networkId)
    assert(entity ~= 0 and DoesEntityExist(entity))
    observe(phase, entity)
    TriggerClientEvent('aircraft_controls:done', source)
end)

observe('zero', 0)
if GetConvar('onesync_enabled', 'false') ~= 'true' and GetConvar('onesync', 'off') == 'off' then return end
CreateThread(function()
    for _, spawn in ipairs({{'buzzard', 'heli'}, {'lazer', 'plane'}, {'adder', 'automobile'}}) do
        local model, kind = table.unpack(spawn)
        local entity = CreateVehicleServerSetter(GetHashKey(model), kind, 0, 0, 30, 0)
        assert(entity ~= 0)
        observe(kind .. '_spawned', entity)
    end
    print('AIRCRAFT-CONTROL|ready')
end)
