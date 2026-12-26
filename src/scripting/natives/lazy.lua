local natives, set = ...
return function(globals, name)
    local native = natives[name]
    if native then set(globals, name, native) end
    return native
end
