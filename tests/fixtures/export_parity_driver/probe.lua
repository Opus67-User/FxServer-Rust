function ExportObservation(id, ...)
    local values = table.pack(...)
    local fields = {}
    for index = 1, values.n do
        local entry = values[index]
        fields[index] = (math.type(entry) or type(entry)) .. ':' .. tostring(entry)
    end
    print(('export-parity %s %d %s'):format(id, values.n, table.concat(fields, '|')))
end

local report = ExportObservation
report('outside', GetInvokingResource(),
    Citizen.InvokeNative(0x4d52fe5b, Citizen.ResultAsString()))
local provider = exports['export_parity_provider']
exports('caller_probe', function() return GetInvokingResource() end)
report('manifest', provider:manifest_probe())
report('wrapper-identity', provider.manifest_probe == provider.manifest_probe)
local payload = {[1] = 'array part', key = 'original key'}
report('runtime', provider:runtime_probe('x\0y', payload, nil, false))
report('restored', GetInvokingResource(), payload.key)
report('nested', provider:nested_probe())
report('return-to-caller', provider:call_driver())
report('hash-invocation-context', provider:hash_caller())
report('cache-update', provider:change_manifest())
report('cached-manifest', provider:manifest_probe())
report('duplicate-export', provider:replace_probe())
report('colon', provider:take_argument('kept'))
report('dot', provider.take_argument('consumed', 'kept'))

local invoke = Citizen.InvokeNative
local as_string = Citizen.ResultAsString()
local ref = Citizen.GetFunctionReference(function(a, b)
    report('ref-callback', GetInvokingResource(), a, b)
    return a + b
end)
local owner, instance, index = ref:match('^(.-):(%d+):(%d+)$')
report('reference-identity', owner, tonumber(instance) == GetInstanceId(), type(index))
report('canonical-reference', ref == Citizen.CanonicalizeRef(tonumber(index)))
report('reference-nonfunction', Citizen.GetFunctionReference({}))
report('named-duplicate', ref == DuplicateFunctionReference(ref))
report('raw-duplicate', ref == invoke(0xf4e2079d, ref, as_string))
local arguments = string.char(0x92, 0x03, 0x04)
local first_result = Citizen.InvokeFunctionReference(ref, arguments)
report('raw-call', type(first_result), #first_result, first_result:byte(1, -1))
report('named-delete', DeleteFunctionReference(ref))
local second_result = Citizen.InvokeFunctionReference(ref, arguments)
report('kept-reference', type(second_result), #second_result, second_result:byte(-1))
report('raw-delete', invoke(0x1e86f206, ref))
local removed_result = Citizen.InvokeFunctionReference(ref, arguments)
report('released-reference', type(removed_result), #removed_result, removed_result:byte(-1))
local invalid = DuplicateFunctionReference(ref)
report('duplicate-released', type(invalid), invalid and invalid:match(':(%-?%d+)$'))
local unknown = 'export_parity_missing:123:1'
report('duplicate-unknown', type(DuplicateFunctionReference(unknown)),
    type(invoke(0xf4e2079d, unknown, as_string)))
local unknown_result = Citizen.InvokeFunctionReference(unknown, arguments)
report('unknown-reference', type(unknown_result), unknown_result and #unknown_result)
