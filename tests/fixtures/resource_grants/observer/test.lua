local previous
RegisterCommand('probe_fs', function(_, args)
    local phase = args[1]
    local function record(label, value)
        print(('CHECK|%s|%s|%s'):format(phase, label, tostring(value)))
    end
    record('read', LoadResourceFile('target', 'readme.txt'))
    record('native', SaveResourceFile('target', phase .. '.txt', phase, #phase))
    record('alias', SaveResourceFile('replacement', phase .. '.txt', phase, #phase))
    local h = io.open('@target/stream-' .. phase .. '.txt', 'wb')
    record('open', type(h))
    if h then
        record('write', type(h:write(phase)))
        record('bytes', LoadResourceFile('target', 'stream-' .. phase .. '.txt'))
        h:close()
    end
    if phase == 'allowed' then previous = io.open('@target/recheck.txt', 'w') end
    if phase == 'read' and previous then
        record('old', type(previous:write('two')))
        previous:close()
    end
    if phase == 'again' then print('CHECK|DONE') end
end, false)
