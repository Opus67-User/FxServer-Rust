local names, createThread, wait, vector3 = ...
local error, ipairs, pcall = error, ipairs, pcall

return function(player, id, control, callback)
    local over = {}
    local function ask(request, ...)
        local answer = control(request, ...)
        if answer == nil then error(over, 0) end
        return answer
    end
    local decoy = { player = player, id = id }
    for _, name in ipairs(names) do
        decoy[name] = function(self, ...)
            while not ask(name, ...) do wait(0) end
            local result
            repeat
                wait(0)
                result = ask("result")
            until result
            return result == 1
        end
    end
    function decoy.getCoords()
        local place = ask("coords")
        return place and vector3(place[1], place[2], place[3]) or nil
    end
    createThread(function()
        local ok, err = pcall(callback, decoy, control)
        if not ok and err ~= over then error(err, 0) end
    end)
end
