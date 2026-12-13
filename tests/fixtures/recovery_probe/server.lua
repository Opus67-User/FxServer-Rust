local function probe()
    local id = MySQL.scalar.await('SELECT CONNECTION_ID()')
    assert(type(id) == 'number')
    print('RECOVERY|connected')
    local ok = pcall(MySQL.scalar.await, 'SELECT SLEEP(8) AS fx_recovery_probe')
    assert(not ok)
    print('RECOVERY|interrupted')
    local row = MySQL.single.await('SELECT CONNECTION_ID() AS id, 42 AS n')
    assert(type(row.id) == 'number' and row.n == 42)
    print('RECOVERY|done')
end

MySQL.ready(function()
    local ok, err = pcall(probe)
    if not ok then print('RECOVERY|error|' .. tostring(err)) end
end)
