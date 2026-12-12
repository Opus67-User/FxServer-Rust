local clients = {}
local function ready(id, step)
    if not id or not GetPlayerName(id) then return end
    local state = clients[id] or {}
    clients[id] = state
    if not state[step] then print('CHATPROBE|' .. step) end
    state[step] = true
    if state.init and state.ready and not state.sent then
        print('CHATPROBE|loaded')
        state.sent = true
        exports.chat:addMessage(id, { args = { 'Fixture', 'Chat delivery test' } })
    end
end

RegisterNetEvent('chat:init', function()
    ready(tonumber(source), 'init')
end)

RegisterNetEvent('chatprobe:ready', function()
    ready(tonumber(source), 'ready')
end)

RegisterNetEvent('chatprobe:ack', function()
    local id = tonumber(source)
    if clients[id] and clients[id].sent then
        clients[id].sent = false
        print('CHATPROBE|done')
    end
end)

AddEventHandler('playerDropped', function()
    clients[tonumber(source)] = nil
end)
