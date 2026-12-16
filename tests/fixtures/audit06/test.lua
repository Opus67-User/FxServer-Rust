local p = promise
local function check(name, run)
    local ok, result = pcall(run)
    assert(ok and result == true, 'audit06 ' .. name .. ' failed ' .. tostring(result))
end

check('init', function()
    local d = p.new(function(x) x:resolve(7) error('late', 0) end)
    return d.state == 3 and d.value == 7
end)

check('throw', function()
    local d = p.new(function() error('bad', 0) end)
    return d.state == 4 and d.value == 'bad'
end)

check('callable', function()
    return p.new(setmetatable({}, {__call = function(_, x) x:resolve(5) end})).value == 5
end)

check('empty', function()
    return next(p.all({}).value) == nil and next(p.map({}).value) == nil and p.first({}).state == 0
end)

check('all', function()
    local a, b = p.new(), p.new()
    local d = p.all({a, b})
    b:reject('B')
    assert(d.state == 0)
    a:resolve('A')
    return d.state == 4 and table.concat(d.value) == 'AB'
end)

check('nested', function()
    local a, b = p.new(), p.new()
    local d = p.all({a})
    a:resolve(b)
    a:reject('late')
    b:resolve(8)
    return d.state == 3 and d.value[1] == 8
end)

check('first', function()
    local a, b = p.new(), p.new()
    local d = p.first({a, b})
    b:reject(2)
    a:resolve(1)
    return d.state == 4 and d.value == 2
end)

check('serial', function()
    local a = p.new()
    local trace = ''
    local d = p.map({'A', 'B', 'C'}, function(v)
        trace = trace .. v
        return v == 'A' and a or p.new():reject(v)
    end)
    assert(trace == 'A')
    a:resolve(1)
    return trace == 'AB' and d.state == 4 and d.value == 'B'
end)

check('order', function()
    return table.concat(p.map({2, 1}, function(v) return p.new():resolve(v) end).value) == '21'
end)

check('early', function()
    local ok, e = pcall(p.map, {1}, function() error('early', 0) end)
    return not ok and e == 'early'
end)

check('late', function()
    local d = p.map({1, 2}, function(v)
        if v == 2 then error('late', 0) end
        return p.new():resolve(1)
    end)
    return d.state == 0
end)
print('audit06 passed 11 cases')
