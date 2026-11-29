function NativeParityResult(scenario, result)
    local kind = math.type(result) or type(result)
    local value = tostring(result)
    if kind == "string" then
        value = "0x" .. result:gsub(".", function(byte)
            return ("%02x"):format(byte:byte())
        end)
    end
    print(("[native-parity] value %s %s %s"):format(scenario, kind, value))
    return result
end
