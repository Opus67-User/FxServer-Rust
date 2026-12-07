local function probe(id, fn, ...)
    local function record(...)
        local values = table.pack(...)
        local parts = {"BRIDGE-PROBE", id, tostring(values.n)}
        for index = 1, values.n do
            local value = values[index]
            if id:sub(1, 4) == "area" then
                value = math.type(value) == "integer" and value > 0
            end
            parts[#parts + 1] = type(value) .. "=" .. tostring(value)
        end
        return parts
    end
    local parts = record(fn(...))
    print(table.concat(parts, "|"))
end
Citizen.CreateThread(function()
    local invoke = Citizen.InvokeNative
    local integer = Citizen.ResultAsInteger()
    local cases = {
        { "coords", 0xDF70B41B, 0, 1.5, 2.5, 3.5 },
        { "heading", 0xE0FF064D, 0, 25.5 },
        { "rotation", 0x0A345EFE, 0, 1.5, 2.5, 3.5, 2, true },
        { "velocity", 0xFF5A1988, 0, 1.5, 2.5, 3.5 },
        { "freeze", 0x65C16D57, 0, true },
        { "decoration", 0x70559AC7, 0, 123, 456 },
        { "tint", 0xA23FE32C, 0, 12, 34 },
        { "area", 0x6228F159, 1.5, 2.5, 3.5, 4.5, 5.5 },
    }
    for _, case in ipairs(cases) do
        probe(case[1], invoke, table.unpack(case, 2))
        probe(case[1] .. "_missing", invoke, case[2])
        probe(case[1] .. "_integer", invoke, case[2], 0, integer)
    end
    probe("coords_vector", invoke, 0xDF70B41B, 0, vector3(1.5, 2.5, 3.5))
    probe("decoration_string", invoke, 0x70559AC7, 0, "collection", "overlay")
    print("BRIDGE-PROBE|complete")
end)
