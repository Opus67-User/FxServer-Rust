local call = ...
local kind, unpack_args = type, table.unpack

local function finish(result, ...)
    if kind(result) ~= 'table' or not result.__cfx_async_retval then return result, ... end
    local pending = promise.new()
    result.__cfx_async_retval(function(values, failure)
        if values then
            pending:resolve(values)
        else
            pending:reject(failure)
        end
    end)
    return unpack_args(Citizen.Await(pending))
end

return function(...)
    return finish(call(...))
end
