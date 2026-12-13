local function probe()
    assert(exports.oxmysql:isReady())
    print('SQLPROBE|ready')
    local value = MySQL.scalar.await('SELECT ? + 2', { 40 })
    assert(tonumber(value) == 42, tostring(value))
    print('SQLPROBE|scalar')
    local text = "Árvíz ' 🐼"
    local row = MySQL.single.await('SELECT ? AS msg', { text })
    assert(row.msg == text, row.msg)
    print('SQLPROBE|single')
    local callback = promise.new()
    MySQL.query('SELECT ? AS n', { 31 }, function(rows, err)
        if err then return callback:reject(err) end
        callback:resolve(rows[1].n)
    end)
    assert(tonumber(Citizen.Await(callback)) == 31)
    print('SQLPROBE|callback')
    local prepared = MySQL.prepare.await('SELECT ? + 1 AS n', { 11 })
    assert(tonumber(prepared) == 12, tostring(prepared))
    print('SQLPROBE|prepare')
    local rows = MySQL.rawExecute.await('SELECT ? AS n', { 18 })
    assert(tonumber(rows[1].n) == 18)
    print('SQLPROBE|raw')
    assert(MySQL.single.await('SELECT 1 WHERE FALSE') == nil)
    assert(MySQL.scalar.await('SELECT @amount + 1', { ['@amount'] = 7 }) == 8)
    print('SQLPROBE|named')
    local pending = {}
    for i = 1, 12 do
        pending[i] = promise.new()
        MySQL.scalar('SELECT ? AS n', { i }, function(...)
            pending[i]:resolve({ select('#', ...), ... })
        end)
    end
    for i = 1, 12 do
        local response = Citizen.Await(pending[i])
        assert(response[1] == 1 and tonumber(response[2]) == i)
    end
    print('SQLPROBE|parallel')
    assert(MySQL.scalar.await("SELECT REPEAT('z', 8192)") == string.rep('z', 8192))
    print('SQLPROBE|large')
    MySQL.query.await('CREATE TABLE fx_rust_sql_probe (id INT AUTO_INCREMENT PRIMARY KEY, label VARCHAR(100) UNIQUE) ENGINE=InnoDB')
    local id = MySQL.insert.await('INSERT INTO fx_rust_sql_probe (label) VALUES (?)', { text })
    assert(id == 1, tostring(id))
    assert(MySQL.update.await('UPDATE fx_rust_sql_probe SET label = ? WHERE id = ?', { 'new', id }) == 1)
    print('SQLPROBE|write')
    local committed = MySQL.transaction.await({
        { query = 'INSERT INTO fx_rust_sql_probe (label) VALUES (?)', values = { 'second' } },
        { query = 'INSERT INTO fx_rust_sql_probe (label) VALUES (?)', values = { 'third' } }
    })
    assert(committed == true)
    assert(MySQL.scalar.await('SELECT COUNT(*) FROM fx_rust_sql_probe') == 3)
    print('SQLPROBE|commit')
    local failed = MySQL.transaction.await({
        "INSERT INTO fx_rust_sql_probe (label) VALUES ('rollback')",
        "INSERT INTO fx_rust_sql_probe (label) VALUES ('second')"
    })
    assert(failed == false)
    assert(MySQL.scalar.await('SELECT COUNT(*) FROM fx_rust_sql_probe') == 3)
    print('SQLPROBE|rollback')
    local ok = pcall(MySQL.query.await, 'SELECT missing_column FROM fx_rust_sql_probe')
    assert(not ok)
    assert(exports.oxmysql:scalar_async('SELECT 9') == 9)
    print('SQLPROBE|recovery')
    MySQL.query.await('DROP TABLE fx_rust_sql_probe')
    print('SQLPROBE|done')
end

MySQL.ready(function()
    local ok, err = pcall(probe)
    if not ok then print('SQLPROBE|error|' .. tostring(err)) end
end)
