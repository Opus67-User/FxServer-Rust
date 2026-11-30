local function record(name, value)
    local kind = math.type(value) or type(value)
    local rendered = tostring(value)
    if kind == "string" then
        rendered = "0x" .. value:gsub(".", function(byte)
            return ("%02x"):format(byte:byte())
        end)
    end
    print(("[startup-status-probe] %s %s %s"):format(name, kind, rendered))
end

record("observer_gametype", GetConvar("gametype", "<unset>"))
record("observer_mapname", GetConvar("mapname", "<unset>"))
record("observer_enhanced", GetConvar("sv_enhancedHostSupport", "<unset>"))
record("observer_convar", GetConvar("probe_runtime_value", "<unset>"))
record("observer_public_convar", GetConvar("ProbePublic", "<unset>"))
record("observer_private_convar", GetConvar("plain_only", "<unset>"))

print("STARTUP_STATUS_OBSERVER_DONE")
