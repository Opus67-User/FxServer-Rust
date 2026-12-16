exports('version', function() return 'original' end)

exports('replace', function()
    exports('version', function() return 'replacement' end)
    return true
end)
