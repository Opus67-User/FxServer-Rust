MySQL.ready(function()
    assert(GetConvar('host_disposable_sql', '') == '1', 'requires a disposable test schema')
    MySQL.query.await('CREATE TABLE IF NOT EXISTS host_restart (id INT PRIMARY KEY, balance INT NOT NULL) ENGINE=InnoDB')
    local function total()
        return tonumber(MySQL.scalar.await('SELECT SUM(balance) FROM host_restart'))
    end
    if GetConvar('host_phase', '') == 'verify' then
        assert(total() == 42)
        assert(MySQL.scalar.await('SELECT balance FROM host_restart WHERE id = 2') == 12)
        print('CHECK|restart|committed')
        MySQL.query.await('DROP TABLE host_restart')
    else
        assert(GetConvar('host_phase', '') == 'seed' and total() == nil)
        assert(MySQL.transaction.await({
            {query='INSERT INTO host_restart VALUES (?, ?)',values={1,30}},
            {query='INSERT INTO host_restart VALUES (?, ?)',values={2,12}}
        }))
        assert(total() == 42)
        print('CHECK|commit|42')
        assert(not MySQL.transaction.await({
            'UPDATE host_restart SET balance = 100 WHERE id = 1',
            'INSERT INTO host_restart VALUES (2,1)'
        }))
        assert(total() == 42)
        print('CHECK|rollback|duplicate')
        local seen
        local committed = MySQL.startTransaction(function(query)
            query('UPDATE host_restart SET balance = balance + ? WHERE id = 2', {5})
            seen = query('SELECT balance FROM host_restart WHERE id = 2')[1].balance
            return false
        end)
        assert(seen == 17 and not committed and total() == 42)
        print('CHECK|rollback|callback')
    end
    print('CHECK|DONE')
end)
