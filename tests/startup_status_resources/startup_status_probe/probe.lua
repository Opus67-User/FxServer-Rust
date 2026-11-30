local function record(name, value)
    local kind = math.type(value) or type(value)
    local rendered = tostring(value)
    if kind == "string" then
        rendered = "0x" .. value:gsub(".", function(byte)
            return ("%02x"):format(byte:byte())
        end)
    end
    print(("[startup-status-probe] %s %s %s"):format(name, kind, rendered))
    return value
end

local gameTypeResult = SetGameType("probe-type")
record("set_gametype_result", gameTypeResult)
local mapNameResult = SetMapName("probe-map")
record("set_mapname_result", mapNameResult)
local enhancedResult = EnableEnhancedHostSupport(false)
record("set_enhanced_false_result", enhancedResult)
local enhancedTrueResult = EnableEnhancedHostSupport(true)
record("set_enhanced_true_result", enhancedTrueResult)
local convarResult = SetConvar("probe_runtime_value", "first-value")
record("setconvar_result", convarResult)
local publicResult = SetConvarServerInfo("ProbePublic", "publish")
record("setconvar_serverinfo_result", publicResult)
record("serverinfo_convar_readback", GetConvar("ProbePublic", "<unset>"))
local updateResult = SetConvar("ProbePublic", "updated")
record("set_public_convar_result", updateResult)
local privateResult = SetConvar("plain_only", "private")
record("set_private_convar_result", privateResult)

record("nul_gametype_result", SetGameType("probe-type\0ignored"))
record("nul_gametype_readback", GetConvar("gametype", "<unset>"))
record("mapname_coercion_result", SetMapName(true))
record("mapname_coercion_readback", GetConvar("mapname", "<unset>"))
SetMapName("probe-map")
SetConvar("coerced_value", setmetatable({}, {__tostring = function() return "coerced" end}))
record("convar_coercion_readback", GetConvar("coerced_value", "<unset>"))
SetConvar("nul_key\0ignored", "nul_value\0ignored")
record("nul_key_readback", GetConvar("nul_key", "<unset>"))
SetConvar("binary_value", "\255byte")
record("binary_value_readback", GetConvar("binary_value", "<unset>"))

local function record_failure(name, callback, ...)
    local succeeded, result = pcall(callback, ...)
    record(name .. "_succeeded", succeeded)
    record(name .. "_result", result)
end

if type(pcall) == "function" then
    record_failure("setgametype_null", SetGameType)
    record_failure("setmapname_false", SetMapName, false)
    record_failure("setconvar_null_value", SetConvar, "null_value")
    record_failure("setconvar_serverinfo_null_value", SetConvarServerInfo, "null_public")
end

print("STARTUP_STATUS_CONVARS_DONE")
