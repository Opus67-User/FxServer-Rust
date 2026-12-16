local standalone = not GetCurrentResourceName
local offsets, reads, repeats = {}, 0, 0
local data
if standalone then
    local function handle(methods)
        return setmetatable({}, {__index = methods})
    end
    local function read(file, position, count)
        assert(count == 256)
        reads = reads + 1
        if offsets then
            if offsets[#offsets] == position then repeats = repeats + 1 end
            offsets[#offsets + 1] = position
        end
        return file:sub(position + 1, position + count)
    end
    assert(loadfile(arg[1] or 'src/scripting/natives/resource_files/vfs.lua'))(
        handle, nil, function() return data end, nil, read, nil, 4096, function() end)
end

local function check(prefix, token)
    data = (prefix .. token):rep(50)
    assert(#data == 200)
    local path = 'numbers90.txt'
    if not standalone then
        local resource = GetCurrentResourceName()
        assert(SaveResourceFile(resource, path, data, #data))
        path = '@' .. resource .. '/' .. path
    end
    local file = assert(io.open(path, 'rb'))
    for i = 1, 50 do
        if offsets then offsets = {} end
        local result = table.pack(file:read('*n'))
        assert(result.n == 1 and result[1] == tonumber(token) and math.type(result[1]) == 'integer')
        assert(file:seek() == i * 4)
        if standalone and offsets then
            assert(offsets[1] == (i - 1) * 4)
            assert(offsets[#offsets] == (i - 1) * 4 + #prefix)
        end
    end
    offsets = nil
    for i = 1, 2 do
        local result = table.pack(file:read('*n'))
        assert(result.n == 1 and result[1] == nil and file:seek() == 200)
    end
    file:close()
end

local function run(trace)
    check('', '+123')
    if trace then offsets = {} end
    check(' ', '+12')
end

run(true)
print('numeric90: 100 integers, offsets 4..200, four EOF checks passed', reads, repeats)
if standalone then
    if arg[2] == 'bench' then
        for i = 1, 3000 do run() end
    else
        assert(repeats == 0 and reads == 154)
    end
end
