local MakeFunctionReference = ...
local type, rawget = type, rawget

return function(func)
    if type(func) == 'function' then
        return MakeFunctionReference(func)
    elseif type(func) == 'table' and rawget(func, '__cfx_functionReference') then
        return MakeFunctionReference(function(...)
            return func(...)
        end)
    end

    return nil
end
