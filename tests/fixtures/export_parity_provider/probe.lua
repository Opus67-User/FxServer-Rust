function manifest_probe()
    return GetInvokingResource(), GetCurrentResourceName(), 'original manifest'
end

exports('change_manifest', function()
    manifest_probe = function()
        return 'new manifest'
    end
end)

exports('runtime_probe', function(text, list, absent, last)
    local original = list.key
    list.key = 'changed'
    return GetInvokingResource(), GetCurrentResourceName(), #text, text:byte(2),
        original, list[1], absent, last, nil
end)

exports('nested_probe', function()
    local before = GetInvokingResource()
    local inside = exports['export_parity_provider']:manifest_probe()
    return before, inside, GetInvokingResource()
end)

exports('call_driver', function()
    local through = exports['export_parity_driver']:caller_probe()
    return through, GetInvokingResource()
end)

exports('replace_probe', function() return 'first' end)
exports('replace_probe', function() return 'last' end)
exports('take_argument', function(argument) return argument end)
exports('hash_caller', function()
    return Citizen.InvokeNative(0x4d52fe5b, Citizen.ResultAsString())
end)
exports('expected_failure', function() error('expected export fixture error') end)
