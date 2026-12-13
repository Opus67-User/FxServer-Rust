local function record(key, ...)
    local row = {'CHECK',key}
    for i=1,select('#',...) do row[#row+1] = tostring((select(i,...))) end
    print(table.concat(row,'|'))
end

local function opened(path)
    local f = io.open(path, 'rb')
    if f then f:close() end
    return f ~= nil
end

CreateThread(function()
    local alias = 'mount_dual'
    local function phase(label)
        record(label, GetResourceMetadata(alias, 'version', 0), GetResourceState(alias),
            LoadResourceFile(alias,'identity'):sub(1,1), opened('@mount_dual/identity'),
            opened(GetResourcePath(alias)..'/identity'))
    end
    phase('both')
    for _, path in ipairs({'@mount_a/identity','@mount_b/identity','resources:/mount_a/identity',
        'citizen:/scripting/lua/scheduler.lua','cache:/identity','memory:/identity','file:/identity'}) do
        record(path, opened(path))
    end
    local path = '@mount_probe/stream.txt'
    local w = assert(io.open(path,'wb'))
    w:write('abcdef')
    local r1, r2 = assert(io.open(path,'rb')), assert(io.open(path,'rb'))
    record('first', r1:read(2),r2:read(3))
    w:seek('set',1)
    w:write('XY')
    record('overwrite',r1:read('a'),r2:read('a'), LoadResourceFile('mount_probe','stream.txt'))
    record('another-reader',opened(path))
    for _,mode in ipairs({'ab','wb','r+'}) do
        local other = io.open(path,mode)
        record('concurrent-'..mode,other ~= nil)
        if other then other:close() end
    end
    record('save',SaveResourceFile('mount_probe','stream.txt','aXY',3))
    local position = w:seek()
    w:close()
    local a = assert(io.open(path,'ab'))
    a:write('tail')
    r1:seek('set',0)
    record('append',r1:read('a'),r2:read('a'),position,a:seek())
    a:close()
    r1:close()
    r2:close()
    StopResource('mount_a')
    Wait(200)
    phase('only-b')
    StartResource('mount_a')
    Wait(200)
    StopResource('mount_b')
    Wait(200)
    phase('only-a')
    StopResource('mount_a')
    Wait(200)
    phase('neither')
    record('DONE')
end)
