local pack, unpack = table.pack, table.unpack
return function(begin)
    return function(...)
        local poll = begin(...)
        while true do
            local result = pack(poll())
            if result[1] then
                return unpack(result, 2, result.n)
            end
            Citizen.Wait(result[2])
        end
    end
end
