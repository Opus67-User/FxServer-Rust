local phase = GetConvarInt("recovery_phase", 0)
local function check(name, actual, expected)
    assert(actual == expected, name)
    print(("KVP-RECOVERY|%d|%s|%s"):format(phase, name, tostring(actual)))
end

local function scan()
    local handle = StartFindKvp("rec_")
    local keys = {}
    while true do
        local key = FindKvp(handle)
        if key == nil then break end
        keys[#keys + 1] = key
    end
    EndFindKvp(handle)
    return table.concat(keys, ",")
end

if phase == 1 then
    SetResourceKvp("rec_delete", "old")
    SetResourceKvpInt("rec_update", 7)
    FlushResourceKvp()
    check("delete", DeleteResourceKvpNoSync("rec_delete"), false)
    check("overwrite", SetResourceKvpIntNoSync("rec_update", -9), false)
    check("insert", SetResourceKvpFloatNoSync("rec_new", 1.25), false)
    check("visible", scan(), "rec_new,rec_update")
elseif phase == 2 then
    check("deleted", GetResourceKvpString("rec_delete"), nil)
    check("updated", GetResourceKvpInt("rec_update"), -9)
    check("new", GetResourceKvpFloat("rec_new"), 1.25)
    check("reopened", scan(), "rec_new,rec_update")
    SetResourceKvpNoSync("rec_barrier", "before")
    SetResourceKvp("rec_barrier", "after")
    DeleteResourceKvpNoSync("rec_new")
    for i = 1, 2000 do SetResourceKvpIntNoSync("kept_" .. i, i) end
    FlushResourceKvp()
    SetResourceKvpIntNoSync("rec_late", 33)
elseif phase == 3 then
    local sum = 0
    for i = 1, 2000 do
        local value = GetResourceKvpInt("kept_" .. i)
        assert(value == i)
        sum = sum + value
    end
    check("retained", sum, 2001000)
    check("barrier", GetResourceKvpString("rec_barrier"), "after")
    check("flushed-delete", GetResourceKvpFloat("rec_new"), 0.0)
    check("late", GetResourceKvpInt("rec_late"), 33)
    check("final", scan(), "rec_barrier,rec_late,rec_update")
else
    error("invalid recovery phase")
end
print("KVP_RECOVERY_DONE_" .. phase)
