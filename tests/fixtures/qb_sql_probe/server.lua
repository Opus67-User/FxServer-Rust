local function probe()
    local id = 'FXRSQL001'
    local qb = exports['qb-core']
    assert(not qb:GetOfflinePlayerByCitizenId(id))
    MySQL.insert.await([[INSERT INTO players (citizenid,cid,license,name,money,charinfo,job,gang,position,metadata)
        VALUES (?,1,'offline_fixture','Test',?,?,'{}','{}','{}','{}')]], {
        id, json.encode({cash=12, bank=150}), json.encode({firstname='Mysql',lastname='Test',phone='0100101',account='FXR01'})
    })
    local first = qb:GetOfflinePlayerByCitizenId(id)
    assert(first.PlayerData.money.cash == 12)
    print('QBSQL|loaded')
    assert(first.Functions.SetMoney('cash', 81, 'test'))
    first.Functions.Save()
    for i=1,50 do
        Wait(100)
        local second = qb:GetOfflinePlayerByCitizenId(id)
        if second.PlayerData.money.cash == 81 then
            assert(second.PlayerData.money.bank == 150)
            print('QBSQL|saved')
            assert(MySQL.update.await('DELETE FROM players WHERE citizenid = ?', { id }) == 1)
            print('QBSQL|done')
            return
        end
    end
    error('save timeout')
end

MySQL.ready(function()
    local ok, err = pcall(probe)
    if not ok then print('QBSQL|error|' .. tostring(err)) end
end)
