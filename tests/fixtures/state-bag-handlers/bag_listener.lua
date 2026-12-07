local function display(value)
    if type(value) == 'table' then
        return 'table:' .. tostring(value.ok) .. ':' .. tostring(#value.text)
    end
    return type(value) .. ':' .. tostring(value)
end

local function observe(label)
    return function(bag, key, value, source, replicate)
        print(table.concat({
            'BAG-PROBE', label, bag, key, display(value), tostring(source),
            tostring(replicate), display(GlobalState[key])
        }, '|'))
    end
end

local primary = AddStateBagChangeHandler('probe', 'global', observe('named'))
local filtered = AddStateBagChangeHandler('other', 'global', observe('unexpected'))
local historical = AddStateBagChangeHandler('', '', observe('wildcard'))
local raw = Citizen.InvokeNative(0x5BA35AAF, 'probe', 'global',
    Citizen.GetFunctionReference(observe('hash')), Citizen.ResultAsInteger())
print(('BAG-PROBE|registered|%s|%s'):format(math.type(primary), math.type(raw)))
print(('BAG-PROBE|lookup|%d|%d'):format(GetEntityFromStateBagName('player:1'),
    Citizen.InvokeNative(0x4BDF1867, 'entity:1234', Citizen.ResultAsInteger())))

RegisterCommand('bag_remove_probe', function()
    RemoveStateBagChangeHandler(primary)
    RemoveStateBagChangeHandler(filtered)
    Citizen.InvokeNative(0xD36BE661, historical)
    Citizen.InvokeNative(0xD36BE661, raw)
    AddStateBagChangeHandler('probe', 'global', observe('lifecycle'))
    print('BAG-PROBE|removed')
end, true)
