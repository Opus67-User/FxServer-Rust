local raw = Citizen.InvokeNative
local integer = Citizen.ResultAsInteger()
local float = Citizen.ResultAsFloat()
local queries = {
    {'body', GetHeliBodyHealth, 0xA886495D, integer},
    {'engine', GetHeliEngineHealth, 0xA0FA0354, integer},
    {'gas_tank', GetHeliGasTankHealth, 0xD4EC7858, integer},
    {'main_rotor', GetHeliMainRotorHealth, 0xF01E2AAB, float},
    {'rear_rotor', GetHeliRearRotorHealth, 0x33EE6E2B, float},
    {'tail_rotor', GetHeliTailRotorHealth, 0xA41BC13D, float},
    {'main_damage', GetHeliMainRotorDamageScale, 0x0C37D668, float},
    {'rear_damage', GetHeliRearRotorDamageScale, 0xC40161E2, float},
    {'tail_damage', GetHeliTailRotorDamageScale, 0x22239130, float},
    {'no_body_explosion', GetHeliDisableExplodeFromBodyDamage, 0x82AFC0A3, integer},
    {'engine_running', GetIsHeliEngineRunning, 0x3EFE38D1, integer},
    {'boom_breakable', IsHeliTailBoomBreakable, 0x23E46BD7, integer},
    {'boom_broken', IsHeliTailBoomBroken, 0x2C59F987, integer},
}

local function value(result)
    if math.type(result) == 'float' then
        return ('float:%.6f'):format(result)
    end
    return (math.type(result) or type(result)) .. ':' .. tostring(result)
end

local function observe(phase, entity)
    for _, query in ipairs(queries) do
        local name, named, hash, marker = table.unpack(query)
        local namedResult = table.pack(named(entity))
        local hashedResult = table.pack(raw(hash, entity, marker))
        print(('HELI-HEALTH|%s|%s|%d|%s|%d|%s'):format(phase, name,
            namedResult.n, value(namedResult[1]), hashedResult.n, value(hashedResult[1])))
    end
    print('HELI-HEALTH|' .. phase .. '|done')
end

RegisterNetEvent('heli_health:probe')
AddEventHandler('heli_health:probe', function(networkId, phase)
    local heli = NetworkGetEntityFromNetworkId(networkId)
    assert(heli ~= 0 and DoesEntityExist(heli))
    observe(phase, heli)
    TriggerClientEvent('heli_health:done', source)
end)

observe('zero', 0)
if GetConvar('onesync_enabled', 'false') ~= 'true' and GetConvar('onesync', 'off') == 'off' then return end
CreateThread(function()
    local heli = CreateVehicleServerSetter(GetHashKey('buzzard'), 'heli', 0, 0, 30, 0)
    local car = CreateVehicleServerSetter(GetHashKey('adder'), 'automobile', 0, 0, 30, 0)
    assert(heli ~= 0 and car ~= 0)
    observe('spawn', heli)
    observe('car', car)
    print('HELI-HEALTH|ready')
end)
