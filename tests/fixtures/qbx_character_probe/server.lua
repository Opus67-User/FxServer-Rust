local function probe()
    local id = 'FXRSQL001'
    local qb = exports['qbx_core']
    assert(not qb:GetOfflinePlayer(id))
    MySQL.insert.await([[INSERT INTO players (citizenid,cid,license,name,money,charinfo,job,gang,position,metadata)
        VALUES (?,1,'offline_fixture','Test',?,?,'{"name":"unemployed","grade":{"level":0}}','{"name":"none","grade":{"level":0}}','{"x":0,"y":0,"z":71,"w":0}','{}')]], {
        id, json.encode({cash=12, bank=150}), json.encode({cid=1,firstname='Mysql',lastname='Test',phone='0100101',account='FXR01'})
    })
    local first = qb:GetOfflinePlayer(id)
    assert(first.PlayerData.money.cash == 12)
    print('QBXCHAR|loaded')
    assert(qb:SetMoney(id, 'cash', 81, 'test'))
    for i=1,50 do
        Wait(100)
        local second = qb:GetOfflinePlayer(id)
        if second.PlayerData.money.cash == 81 then
            assert(second.PlayerData.money.bank == 150)
            print('QBXCHAR|saved')
            assert(MySQL.update.await('DELETE FROM players WHERE citizenid = ?', { id }) == 1)
            print('QBXCHAR|done')
            return
        end
    end
    error('save timeout')
end

MySQL.ready(function()
    local ok, err = pcall(probe)
    if not ok then print('QBXCHAR|error|' .. tostring(err)) end
end)
