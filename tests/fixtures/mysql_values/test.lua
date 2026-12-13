local function inspect(value)
    if type(value) == 'table' then
        local items = {}
        for k, v in pairs(value) do
            items[#items + 1] = tostring(k) .. '=' .. inspect(v)
        end
        table.sort(items)
        return 'table(' .. table.concat(items, ',') .. ')'
    end
    if type(value) == 'string' then
        return 's:' .. (value:gsub('.', function(ch) return ('%02x'):format(ch:byte()) end))
    end
    if type(value) == 'number' then return math.type(value) .. ':' .. tostring(value) end
    return type(value) .. ':' .. tostring(value)
end
local function show(label, f)
    local result = table.pack(pcall(f))
    local fields = {'CHECK', label}
    if result[1] then
        for i = 2, result.n do fields[#fields + 1] = inspect(result[i]) end
    else
        fields[3] = 'error'
    end
    print(table.concat(fields, '|'))
end
MySQL.ready(function()
    local queries = {
        {'bytes',"UNHEX('00017f80ffc3a9')"},
        {'empty',"UNHEX('')"},
        {'ascii',"CAST('abc' AS BINARY)"},
        {'zeros',"CAST('a' AS BINARY(5))"},
        {'nul',"CONCAT('left', CHAR(0), 'right')"},
        {'bit1',"b'1'"}, {'bit0',"b'0'"}, {'bitmany',"b'101101'"},
        {'nil','NULL'}, {'true','TRUE'}, {'one','1'}, {'double','1.25E1'},
        {'big','CAST(9007199254740993 AS UNSIGNED)'},
        {'huge','CAST(18446744073709551615 AS UNSIGNED)'},
        {'dec','CAST(1234.56 AS DECIMAL(20,2))'},
        {'json',"JSON_OBJECT('num',42,'ready',true)"},
        {'time',"CAST('2026-03-01 02:03:04' AS DATETIME)"}
    }
    for _, q in ipairs(queries) do
        show(q[1],function()return MySQL.scalar.await('SELECT ' .. q[2]) end)
    end
    show('row',function()return MySQL.single.await("SELECT UNHEX('0080ff') AS data, NULL AS blank, 42 AS id")end)
    show('prepared',function()return MySQL.prepare.await("SELECT UNHEX(?) AS data", {'ff0080'})end)
    show('rows',function()return MySQL.query.await("SELECT UNHEX('0080ff') AS data UNION ALL SELECT UNHEX('41')") end)
    for i, val in ipairs({'abc','a\0b','a\0\255b','\128\255',string.rep('Z',19)}) do
        show('arg'..i,function()return MySQL.scalar.await('SELECT HEX(?)',{val}) end)
        show('param'..i,function()return MySQL.prepare.await('SELECT HEX(?)',{val}) end)
    end
    show('callback',function()
        local result = promise.new()
        MySQL.scalar("SELECT UNHEX('0080ff')",function(value) result:resolve(value) end)
        return Citizen.Await(result)
    end)
    show('late',function()return MySQL.scalar.await('SELECT 42')end)
    print('CHECK|DONE')
end)
