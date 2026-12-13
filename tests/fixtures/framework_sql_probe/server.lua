local function jobs()
    local esx = exports.es_extended:getSharedObject()
    local grade = MySQL.single.await('SELECT salary FROM job_grades WHERE job_name = ? AND grade = 0', { 'unemployed' })
    assert(esx.DoesJobExist('unemployed', 0))
    assert(esx.GetJobs().unemployed.grades['0'].salary == grade.salary)
    print('FWSQL|jobs')
end

local function stash()
    local inventory = exports.ox_inventory
    local name = 'fx_rust_sql_stash'
    local query = 'SELECT data FROM ox_inventory WHERE owner = ? AND name = ?'
    local args = { '', name }
    assert(not MySQL.single.await(query, args))
    inventory:RegisterStash(name, 'Test', 5, 5000)
    assert(inventory:AddItem(name, 'water', 2))
    inventory:RemoveInventory(name)
    local stored = json.decode(MySQL.scalar.await(query, args))
    assert(stored[1].name == 'water' and stored[1].count == 2)
    print('FWSQL|saved')
    assert(inventory:GetItemCount(name, 'water') == 2)
    print('FWSQL|reloaded')
    inventory:RemoveInventory(name)
    assert(MySQL.update.await('DELETE FROM ox_inventory WHERE owner = ? AND name = ?', args) == 1)
end

local function ox()
    local core = exports.ox_core
    assert(GetResourceState('ox_core') == 'started')
    assert(GetConvar('mysql_connection_string', '') == '')
    assert(next(core:GetPlayerCalls()))
    assert(next(core:GetAccountCalls()))
    assert(next(core:GetVehicleCalls()))
    print('FWSQL|methods')
    local licenses = core:GetLicenses()
    assert(#licenses > 0 and #licenses == MySQL.scalar.await('SELECT COUNT(*) FROM ox_licenses'))
    assert(core:GetLicense(licenses[1].name).label == licenses[1].label)
    print('FWSQL|licenses')
    local name = 'fxrustprobe'
    local query = 'SELECT label FROM ox_groups WHERE name = ?'
    assert(not MySQL.scalar.await(query, {name}))
    core:CreateGroup({name = name, label = 'Test group', type = 'probe', colour = 1, grades = {{label = 'Member'}}})
    assert(MySQL.scalar.await(query, {name}) == 'Test group')
    assert(GlobalState['group.' .. name].label == 'Test group')
    core:DeleteGroup(name)
    assert(not MySQL.scalar.await(query, {name}))
    assert(GlobalState['group.' .. name] == nil)
    print('FWSQL|group')
    stash()
end

MySQL.ready(function()
    Wait(2500)
    local probe = ({ es_extended = jobs, qbx_core = stash, ox_core = ox })[GetConvar('audit_framework', '')]
    local ok, err = pcall(probe)
    if ok then print('FWSQL|done') else print('FWSQL|error|' .. tostring(err)) end
end)
