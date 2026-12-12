local function probe()
    MySQL.query.await('CREATE TABLE fx_callback_probe (id INT PRIMARY KEY) ENGINE=InnoDB')
    local committed = MySQL.startTransaction(function(query)
        query('INSERT INTO fx_callback_probe VALUES (?)', { 10 })
        local rows = query('SELECT id FROM fx_callback_probe')
        assert(rows[1].id == 10)
        return true
    end)
    assert(committed == true)
    assert(MySQL.scalar.await('SELECT COUNT(*) FROM fx_callback_probe') == 1)
    print('TXPROBE|commit')
    local rolled = MySQL.startTransaction(function(query)
        query('INSERT INTO fx_callback_probe VALUES (?)', { 20 })
        return false
    end)
    assert(rolled == false)
    assert(MySQL.scalar.await('SELECT COUNT(*) FROM fx_callback_probe') == 1)
    print('TXPROBE|rollback')
    MySQL.query.await('DROP TABLE fx_callback_probe')
    print('TXPROBE|done')
end

MySQL.ready(function()
    local ok, err = pcall(probe)
    if not ok then print('TXPROBE|error|' .. tostring(err)) end
end)
