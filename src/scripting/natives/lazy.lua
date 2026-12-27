local natives, rg, rs, compile = ...

return function(t, n)
    local v = rg(t, n)

    if v == nil and natives[n] then
        v = compile(n)
        rs(t, n, v)
    end

    return v
end
