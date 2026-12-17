RegisterNetEvent('probe:raw', function(...)
    print('argc|' .. select('#', ...))
end)
