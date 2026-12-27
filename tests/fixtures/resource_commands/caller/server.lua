records = {}

AddEventHandler('commands:record', function(label, value)
    records[#records + 1] = label .. ' ' .. tostring(value)
    print('CHECK|' .. #records .. '|' .. records[#records])
end)

local function run(command)
    ExecuteCommand(command)
    TriggerEvent('commands:record', command, GetResourceState('target'))
end

RegisterCommand('nested', function() run('restart target') end, false)

run('ensure target')
CreateThread(function()
    Wait(100)
    for _, command in ipairs({
        'ensure target', 'stop target', 'start target', 'start target', 'nested', 'refresh', 'stop missing', 'stop target'
    }) do run(command) end
    TriggerEvent('commands:record', 'done')
end)
