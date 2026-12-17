fx_version 'cerulean'
game 'gta5'
server_only 'yes'
node_version '22'
probe_coroutine(type(coroutine))
probe_json(type(json.decode))
local function outcome(fn)
    local ok, value = pcall(fn)
    return ok and tostring(value) or 'error'
end
probe_resume(outcome(function()
    local thread = coroutine.create(function(n) return n + 1 end)
    local ok, value = coroutine.resume(thread, 41)
    return ok and value
end))
probe_decode(outcome(function()
    return json.decode('{"answer":42}').answer
end))
server_scripts {'probe.lua', 'probe.js'}
