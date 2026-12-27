function man(...) return select('#', ...), ... end
exports('cb', function(f, ...) return f(...) end)
exports('tab', function(t) return t end)
exports('fn', function() return function(a) return a * 2 end end)
exports('src', function() return source, GetInvokingResource() end)
AddEventHandler('runtime_peer:ev', function(a, f) if f then f(a, source, GetInvokingResource()) end end)
AddEventHandler('runtime_peer:cancel', function() CancelEvent() end)
