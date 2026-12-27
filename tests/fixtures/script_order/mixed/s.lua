steps = {}

function step(name)
    steps[#steps + 1] = name
    print('CHECK|' .. #steps .. '|' .. name)
end

AddEventHandler('step', step)
