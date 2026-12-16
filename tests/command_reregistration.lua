local phase = 0

local function advance()
    if phase == 3 then return end
    phase = phase + 1
    local generation = phase
    for _, name in ipairs({"public_first", "restricted_first"}) do
        local restricted = (name == "public_first") == (generation == 2)
        RegisterCommand(name, function(source)
            print(("handler|%s|%d|%d"):format(name, generation, source))
        end, restricted)
        local allowed = IsPrincipalAceAllowed("identifier.license:command_probe", "command." .. name)
        print(("ace|%s|%d|%s|%s"):format(name, generation, tostring(restricted), tostring(allowed)))
        ExecuteCommand(name)
    end
end

RegisterCommand("next_registration", function(source)
    if source == 0 then advance() end
end, true)

advance()
if GetConvar("command_probe_auto", "0") == "1" then
    ExecuteCommand("next_registration")
    ExecuteCommand("next_registration")
end
