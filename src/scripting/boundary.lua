local submitBoundaryStart = ...
local table_pack, table_unpack, coroutine_running = table.pack, table.unpack, coroutine.running
local boundaryIdx = 1

local function dummyUseBoundary(idx)
    return nil
end

local function getBoundaryFunc(bfn, bid)
    return function(fn, ...)
        local boundary = bid or ... or boundaryIdx

        local submit, running = bfn, coroutine_running





        local wrap = function(...)
            local use, id = dummyUseBoundary, boundary

            local pack, result = table_pack, fn(...)
            return result, table_unpack
        end

        local result = wrap(...)



        return result
    end
end

local runWithBoundaryStart = getBoundaryFunc(submitBoundaryStart)

return function(callback, id)
    return runWithBoundaryStart(callback, id)
end
