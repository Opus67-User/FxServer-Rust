if GetConvarInt('fxserver_character_probe', 0) ~= 1 then return end
local started = false
local function run(src)
    local core = exports['qb-core']:GetCoreObject()
    local id = 'FXTEST001'
    local query = 'SELECT money FROM players WHERE citizenid = ?'
    assert(not MySQL.single.await(query, {id}))
    assert(core.Player.Login(src, nil, { citizenid = id, cid = 1 }))
    local player = core.Functions.GetPlayer(src)
    assert(player.PlayerData.citizenid == id)
    print('QBCHAR|login')
    for i = 1, 50 do
        if MySQL.single.await(query, {id}) then break end
        Wait(100)
    end
    assert(player.Functions.SetMoney('cash', 81, 'character probe'))
    core.Player.Logout(src)
    assert(not core.Functions.GetPlayer(src))
    print('QBCHAR|logout')
    for i = 1, 50 do
        local money = MySQL.scalar.await(query, {id})
        if money and json.decode(money).cash == 81 then break end
        Wait(100)
    end
    assert(core.Player.Login(src, id))
    local loaded = core.Functions.GetPlayer(src)
    assert(loaded.PlayerData.money.cash == 81)
    print('QBCHAR|reload')
    core.Player.Logout(src)
    print('QBCHAR|done')
end

RegisterNetEvent('qbprobe:ready', function()
    local src = tonumber(source)
    if started or not src or not GetPlayerName(src) then return end
    started = true
    print('QBCHAR|ready')
    local ok, err = pcall(run, src)
    if not ok then print('QBCHAR|error|' .. tostring(err)) end
end)
