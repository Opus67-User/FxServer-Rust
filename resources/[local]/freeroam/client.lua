local locations = {
    { x = 195.17, y = -933.77, z = 30.69, heading = 144.5 },
    { x = 293.09, y = 180.47, z = 104.28, heading = 70.5 },
    { x = -1850.13, y = -1231.75, z = 13.02, heading = 140.5 },
    { x = -1204.93, y = -1560.52, z = 4.61, heading = 35.5 },
    { x = 105.04, y = -1940.02, z = 20.81, heading = 50.5 },
    { x = -545.51, y = -215.52, z = 37.68, heading = 210.5 },
}
local registered = {}

AddEventHandler('onClientResourceStart', function(name)
    if name ~= 'spawnmanager' and name ~= GetCurrentResourceName() then return end
    if #registered > 0 or GetResourceState('spawnmanager') ~= 'started' then return end
    for index, location in ipairs(locations) do
        location.model = 'a_m_y_skater_01'
        registered[index] = exports.spawnmanager:addSpawnPoint(location)
    end
    exports.spawnmanager:setAutoSpawn(true)
    exports.spawnmanager:forceRespawn()
end)

AddEventHandler('onResourceStop', function(name)
    if name == 'spawnmanager' then
        registered = {}
    elseif name == GetCurrentResourceName() and #registered > 0 then
        for _, point in ipairs(registered) do
            exports.spawnmanager:removeSpawnPoint(point)
        end
        exports.spawnmanager:setAutoSpawn(false)
    end
end)
