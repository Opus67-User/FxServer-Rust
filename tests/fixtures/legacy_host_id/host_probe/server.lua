local function probe(name, ...)
    print(("HOST-ID-PROBE|%s|%d|%s"):format(name, select("#", ...), tostring((...))))
end

probe("named", GetHostId())
probe("hash-default", Citizen.InvokeNative(0x5f70f5a3))
probe("hash-string", Citizen.InvokeNative(0x5f70f5a3, Citizen.ResultAsString()))
print("HOST-ID-PROBE|done")

if GetConvar("host_probe_live", "0") == "1" then
    Citizen.CreateThread(function()
        local phase = 0
        local first
        while phase < 3 do
            local current = GetHostId()
            if phase == 0 and current ~= nil then
                first = current
                phase = 1
            elseif phase == 1 and current == nil then
                phase = 2
            elseif phase == 2 and current ~= nil then
                phase = 3
            else
                Wait(15)
                goto continue
            end
            local raw = Citizen.InvokeNative(0x5f70f5a3, Citizen.ResultAsString())
            print(("HOST-ID-LIVE|%d|%s|%s|%s"):format(
                phase, type(current), tostring(raw == current), tostring(current == first)))
            ::continue::
        end
        print("HOST-ID-LIVE|done")
    end)
end
