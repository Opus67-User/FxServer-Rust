assert(probeValue == 72)
CreateThread(function()
    Wait(10)
    probeValue = 73
end)
exports('probe', function() return probeValue end)
exports('echo', function(...) return select('#', ...), ... end)
