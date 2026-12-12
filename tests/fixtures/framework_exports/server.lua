local target = GetConvar('audit_framework', '')
local probes = {
    ['pma-voice'] = function()
        return type(exports['pma-voice']:getPlayersInRadioChannel(9999)) == 'table'
    end,
    ['qb-core'] = function()
        local core = exports['qb-core']:GetCoreObject()
        return type(core.Functions.GetPlayer) == 'function'
    end,
    oxmysql = function() return exports.oxmysql:isReady() == true end,
    ox_lib = function() return exports.ox_lib:hasLoaded() == true end,
    es_extended = function() return type(exports.es_extended:getSharedObject()) == 'table' end,
    ox_inventory = function() return type(exports.ox_inventory:Items()) == 'table' end,
    qbx_core = function() return type(exports.qbx_core:GetPlayersData()) == 'table' end,
}

local function measure(stage, name, probe)
    local state = GetResourceState(target)
    local ok, value = pcall(probe)
    local result = ok and (value == true and 'pass' or 'false') or 'error'
    print(('FRAMEWORK|%s|%s|%s|%s|%s'):format(stage, target, name, state, result))
end

local function sample(stage)
    measure(stage, 'export', probes[target])
    if target == 'es_extended' then
        measure(stage, 'GetPlayerFromId', function()
            return type(exports.es_extended:getSharedObject().GetPlayerFromId) == 'function'
        end)
    end
end

assert(probes[target], 'Set audit_framework to the exact target resource name')
sample('startup')
CreateThread(function()
    Wait(2000)
    sample('delayed')
    print('FRAMEWORK|done')
end)
