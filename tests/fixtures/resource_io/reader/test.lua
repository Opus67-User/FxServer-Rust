local function record(label, f)
    local result = table.pack(pcall(f))
    local fields = {'CHECK', label}
    if result[1] then
        for i = 2, result.n do
            local value = result[i]
            local kind = type(value)
            if kind == 'string' then
                value = 's:' .. value:gsub('\n','~'):gsub('\r','!'):gsub('%z','?')
            elseif kind == 'userdata' or kind == 'table' or kind == 'function' then
                value = kind
            else
                value = tostring(value)
            end
            fields[#fields + 1] = value
        end
    else
        fields[3] = 'error'
        fields[4] = tostring(result[2]):gsub('^.-:%d+: ', '')
    end
    print(table.concat(fields, '|'))
end

local function directory(path)
    local dir = assert(io.readdir(path))
    local names = {}
    for name in dir:lines() do names[#names + 1] = name end
    return type(dir), table.concat(names, ','), dir:close()
end

local function contents(path)
    local file, err, code = io.open(path, 'rb')
    if not file then return nil, type(err), code end
    return type(file), file:read('a'), file:close()
end

for _, item in ipairs({
    {'own', GetResourcePath('reader') .. '/files'},
    {'other', GetResourcePath('archive') .. '/files'},
    {'mount', '@reader/files'}, {'provider', '@archive/files'},
    {'alias', '@supplier/files'}, {'case', '@READER/files'}, {'bare', 'files'},
    {'relative', './files'}, {'backslash', '@reader\\files'}, {'slash', '@reader/files/'},
    {'normalized', '@reader/files/./nested/..'}, {'double', '@reader//files'},
    {'missing', '@reader/absent'}, {'unknown', '@doesnotexist/files'}
}) do
    local name, path = item[1], item[2]
    record('dir-' .. name, function() return directory(path) end)
    record('file-' .. name, function() return contents(path .. '/a.txt') end)
end

record('root', function() return directory('@archive') end)
record('native', function()
    return LoadResourceFile('supplier', 'files/a.txt'), LoadResourceFile('reader', 'files/b.bin'),
        LoadResourceFile('reader', '@archive/files/a.txt'), LoadResourceFile('reader', '/files/a.txt')
end)
record('iterator', function()
    local dir = io.readdir('@archive/files')
    local nextFile = dir:lines()
    return io.type(dir), nextFile(), nextFile(), nextFile(), select('#', nextFile()), dir:close(), dir:close()
end)
record('identity', function()
    local dir, file = io.readdir('@archive/files'), io.open('@archive/files/a.txt')
    local d, f = getmetatable(dir), getmetatable(file)
    local names = tostring(dir)
    dir:close()
    file:close()
    return d.__name, f.__name, type(f.__index), names, tostring(dir), tostring(file)
end)
record('directory-reopen', function()
    local dir = io.readdir('@archive/files')
    dir:close()
    return dir:lines()
end)
record('file-signature', function()
    local names = {}
    for name in pairs(io) do names[#names + 1] = name end
    table.sort(names)
    return table.concat(names, ','), io.type(io.stdout), io.type(io.stderr), io.type(io.stdin)
end)

local file = '@reader/numbers.txt'
local data = '12.5 apples\nsecond\n'
assert(SaveResourceFile('reader', 'numbers.txt', data, #data) == 1)
local function read(name, fn)
    record(name, function()
        local h = assert(io.open(file))
        local values = table.pack(fn(h))
        if io.type(h) == 'file' then h:close() end
        return table.unpack(values, 1, values.n)
    end)
end

read('default', function(h) return h:read(), h:read(), h:read() end)
read('lines', function(h) local n = h:lines() return n(), n(), select('#', n()) end)
read('formats', function(h) return h:read('l', '*L', 'l') end)
read('number', function(h) return h:read('*n', 'l', 'a') end)
read('invalid-number', function(h) return h:read('n'), h:read('n'), h:read('a') end)
read('characters', function(h) return h:read(0), h:read(2), h:read(3), h:read(30), h:read(0) end)
read('eof', function(h) return h:read('*a'), h:read('a'), h:read(1) end)
read('seek', function(h) return h:seek(), h:seek('end', -4), h:read(3), h:seek('cur', -2), h:read(2) end)
read('buffer', function(h) return h:setvbuf('no'), h:setvbuf('line', 20), h:setvbuf('full') end)
read('bad-buffer', function(h) return h:setvbuf('other') end)
read('bad-seek', function(h) return h:seek('bad') end)
read('bad-offset', function(h) return h:seek('cur', 0.5) end)
read('bad-format', function(h) return h:read('bad') end)
read('flush', function(h) return h:flush() end)
read('close', function(h) return io.type(h), io.close(h), io.type(h) end)
read('close-twice', function(h) h:close() return h:close() end)
read('closed', function(h) h:close() return h:read('a') end)
read('readonly', function(h) return h:write('hello') end)
read('bad-write', function(h) return h:write({}) end)
record('module-lines', function() return type(io.lines(file)), select('#', io.lines(file)()) end)
record('unknown', function() return io.open('@reader/missing.txt', 'r') end)

for _, mode in ipairs({'r', 'r+', 'rb+', 'a', 'ab+', 'w', 'wb+', 'x', ''}) do
    record('update-' .. mode, function()
        assert(SaveResourceFile('reader', 'changes.txt', 'abcde', 5) == 1)
        local h = assert(io.open('@reader/changes.txt', mode))
        local start, first = h:seek(), h:read(1)
        local pos, written = h:seek('set', 1), type(h:write('X'))
        local flush, after = h:flush(), h:seek()
        local reset, text = h:seek('set', 0), h:read('a')
        h:close()
        return start, first, pos, written, flush, after, reset, text, LoadResourceFile('reader', 'changes.txt')
    end)
end
record('other-existing', function()
    local h = assert(io.open('@archive/files/a.txt', 'w'))
    local written, message, code = h:write('denied')
    return h:read('a'), written, message, code, h:close()
end)
record('other-missing', function() return io.open('@archive/new.txt', 'wb') end)
record('binary', function()
    local h = assert(io.open('@reader/new.txt', 'wb'))
    local r = h:write('abc', 42, '\0x')
    return type(r), h:flush(), h:close(), LoadResourceFile('reader', 'new.txt')
end)
record('visibility', function()
    local h = assert(io.open(file, 'r'))
    local first = h:read(1)
    assert(SaveResourceFile('reader', 'numbers.txt', '234567', 6) == 1)
    return first, h:read('a'), h:close()
end)
print('CHECK|DONE')
