local pack, unpack, error = table.pack, table.unpack, error

return {

    index = function(t, k)
        error('Cannot index a funcref', 2)
    end,

    newindex = function(t, k, v)
        error('Cannot set indexes on a funcref', 2)
    end,
    call = function(begin) return
        function(t, ...)
            local poll = begin(t, ...)

            while true do
                local result = pack(poll())

                if result[1] then
                    return unpack(result, 2, result.n)
                elseif result[1] == nil then
                    error(result[2], 2)
                end

                Citizen.Wait(result[2])
            end

















        end
    end
}
