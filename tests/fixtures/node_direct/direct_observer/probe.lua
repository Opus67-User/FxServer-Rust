CreateThread(function()
    Wait(500)
    for _, suffix in ipairs({'js', 'cjs', 'mjs'}) do
        print('CHECK|state|' .. suffix .. '|' .. GetResourceState('direct_' .. suffix))
    end
    print('CHECK|DONE')
end)
