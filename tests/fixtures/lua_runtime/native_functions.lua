local function values()
    local list = {string = '', vector = vector3(1, 2, 3), thread = coroutine.create(print), marker = Citizen.ResultAsInteger()}
    list.file = io.open(GetResourcePath(GetCurrentResourceName()) .. '/probe.lua')
    return list
end

function disguised(names)
    local seen, found = {}, {}
    local function visit(value, path)
        local kind = type(value)
        if seen[value] or (kind ~= 'table' and kind ~= 'function') then return end
        seen[value] = true
        if kind == 'function' then
            if debug.getinfo(value, 'S').what == 'C' and pcall(string.dump, value) then found[#found + 1] = path end
            return
        end
        for key, child in next, value do visit(child, path .. '.' .. tostring(key)) end
        visit(debug.getmetatable(value) or 0, path .. '<metatable>')
    end
    visit(_G, '_G')
    for name, value in pairs(values()) do visit(debug.getmetatable(value) or 0, name) end
    for _, name in ipairs({'read', 'write', 'lines', 'close', 'seek', 'flush', 'setvbuf'}) do
        visit(values().file[name], 'file.' .. name)
    end
    for _, name in ipairs(names) do visit(_G[name], name) end
    table.sort(found)
    return found
end
