local pistol = 0x1B06D571
local clip = 0xFED0FD71
local inventory_cases = {
    { "GiveWeaponComponentToPed", 0x3E1E286D, { "WEAPON_PISTOL", "COMPONENT_PISTOL_CLIP_01" }, { pistol, clip } },
    { "GiveWeaponToPed", 0xC4D88A85, { "Weapon_Pistol", 42, true, false }, { pistol, 42, true, false } },
    { "RemoveAllPedWeapons", 0xA44CE817, { true }, { true } },
    { "RemoveWeaponComponentFromPed", 0x412AA00D, { "weapon_pistol", "component_pistol_clip_01" }, { pistol, clip } },
    { "RemoveWeaponFromPed", 0x9C37F220, { "weapon_pistol" }, { pistol } },
    { "SetCurrentPedWeapon", 0xB8278882, { pistol, true }, { pistol, true } },
    { "SetPedAmmo", 0xBF90DF1A, { "weapon_pistol", -7 }, { pistol, -7 } },
}

local function record_inventory(case, fn, ...)
    local result = table.pack(fn(...))
    local fields = { "PED-WEAPON", case, tostring(result.n) }
    for index = 1, result.n do
        fields[#fields + 1] = type(result[index]) .. "=" .. tostring(result[index])
    end
    print(table.concat(fields, "|"))
end

local function run_ped_inventory(phase, ped)
    for _, case in ipairs(inventory_cases) do
        local name, hash, named, raw = table.unpack(case)
        record_inventory(phase .. ".named." .. name, _G[name], ped, table.unpack(named))
        record_inventory(phase .. ".hash." .. name, Citizen.InvokeNative, hash, ped, table.unpack(raw))
    end
    record_inventory(phase .. ".give.flag_words", GiveWeaponToPed, { __data = ped }, pistol, 0, 256, 2)
    record_inventory(phase .. ".ammo.default", Citizen.InvokeNative, 0xBF90DF1A, ped, pistol, Citizen.ResultAsInteger())
end

CreateThread(function()
    run_ped_inventory("missing", 0)
    print("PED-WEAPON|missing.complete")
end)

RegisterNetEvent("ped_weapon:probe", function(object_id)
    local ped = NetworkGetEntityFromNetworkId(object_id)
    if ped == 0 then
        print("PED-WEAPON|owned.no-ped")
        return
    end
    run_ped_inventory("owned", ped)
    print("PED-WEAPON|owned.complete")
end)
