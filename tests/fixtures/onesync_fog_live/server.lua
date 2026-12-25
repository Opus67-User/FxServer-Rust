local function stage(name, points, first, second, enabled)
    return {name = name, points = points, expected = {first, second or first}, enabled = enabled ~= false}
end

local open = {{195.0, -934.0, 31.0}, {203.0, -934.0, 31.0}}
local wall = {{301.0, -980.0, 36.8}, {308.0, -980.0, 36.8}}
local glass = {{306.0, -961.0, 36.8, 180.0}, {306.0, -966.0, 36.8, 0.0}}
local stages = {
    stage('open', open, 10),
    stage('concrete', wall, 0),
    stage('disabled', wall, 10, 10, false),
    stage('enabled', wall, 0),
    stage('glass', glass, 10),
    stage('return', open, 10),
}
local lower = {420.0, 5520.0, 749.4, 1.2}
local observer = {195.0, -949.0, 31.0, 1.2}
local function car(y, heading)
    return {207.0, y, 31.0, 1.2, heading}
end
local forward = stage('forward', {observer, car(-954.5, 0.0)}, 10, 0)
forward.travel = 3.5
local runway = stage('runway', {{-1310.0, -3150.0, 14.8, 1.2, 0.0}, {-1310.0, -3130.0, 14.8, 1.2, 0.0}}, 10)
runway.travel = 40.0
local chase = {
    stage('low', {{420.0, 5532.0, 756.4, 0.65}, lower}, 0),
    stage('high', {{420.0, 5532.0, 756.4, 2.1}, lower}, 10, 0),
    stage('covered', {observer, car(-957.0, 0.0)}, 0),
    stage('corner', {observer, car(-954.5, 0.0)}, 10, 0),
    stage('sideways', {observer, car(-954.5, 90.0)}, 0),
    forward,
    stage('clear', {observer, car(-951.0, 0.0)}, 10),
    stage('covered-again', {observer, car(-957.0, 0.0)}, 0),
    runway,
}
local cabin = {{-1270.0, -3142.2, 14.95, 0.65}, {-1270.0, -3137.8, 14.95, 0.65}}
local pushed = stage('pushed', cabin, 10)
pushed.push = {-1270.0, -3140.0, 13.95}
local props = {
    stage('game-prop', {{509.74, -2112.5, 6.0, 0.65}, {504.74, -2110.24, 6.0, 0.65}}, 0),
    stage('custom-prop', {{-1310.0, -3143.5, 14.95, 0.65}, {-1310.0, -3136.5, 14.95, 0.65}}, 0),
    stage('beside-prop', {{-1295.0, -3143.5, 14.95, 0.65}, {-1295.0, -3136.5, 14.95, 0.65}}, 10),
    stage('cabin', cabin, 0),
    pushed,
}
local busy, sequence, reports = false, 0, {}

RegisterNetEvent('fogProbe:result', function(token, present, streamed, vehicles, seated, firstAlpha, alphaDelay)
    local report = reports[tonumber(source)]
    if token ~= sequence or not report or report.expected == nil or report.ok ~= nil then return end
    local expected = report.expected
    local cars = report.vehicle and expected or 0
    report.ok = present == expected and streamed == expected and vehicles == cars and seated == cars
    print(('FOG|%s|peer=%s|ped=%s|object=%s|car=%s|seated=%s'):format(
        report.stage, source, present, streamed, vehicles, seated))
    if report.appearance then
        report.ok = report.ok and type(alphaDelay) == 'number' and alphaDelay >= 0 and alphaDelay <= 150
        print(('FOG|appearance|stage=%s|peer=%s|first=%s|opaqueMs=%s'):format(
            report.stage, source, firstAlpha, alphaDelay))
    end
end)

RegisterNetEvent('fogProbe:motion', function(token, frames, drops, travel)
    local report = reports[tonumber(source)]
    if token ~= sequence or not report or not report.travel or report.ok ~= nil then return end
    if type(frames) ~= 'number' or type(travel) ~= 'number' then return end
    report.ok = frames >= 10 and drops == 0 and travel > report.travel - 1
    print(('FOG|moving|stage=%s|peer=%s|frames=%s|drops=%s|travel=%.2f'):format(
        report.stage, source, frames, drops, travel))
end)

local function participant(id, point)
    local ped = GetPlayerPed(tostring(id))
    assert(ped ~= 0, 'missing player')
    local vehicle = GetVehiclePedIsIn(ped, false)
    if point[5] then
        assert(vehicle ~= 0 and GetPedInVehicleSeat(vehicle, -1) == ped, 'driver mismatch')
        assert(math.abs((GetEntityHeading(vehicle) - point[5] + 180) % 360 - 180) < 2, 'heading mismatch')
    else
        assert(vehicle == 0, 'unexpected vehicle')
    end
    local entity = vehicle ~= 0 and vehicle or ped
    local expected = vector3(table.unpack(point, 1, 3))
    assert(#(GetEntityCoords(entity) - expected) < 0.3, 'position mismatch')
    local object = NetworkGetNetworkIdFromEntity(ped)
    local carId = vehicle ~= 0 and NetworkGetNetworkIdFromEntity(vehicle) or 0
    assert(object > 0 and (vehicle == 0 or carId > 0), 'missing network id')
    return object, carId
end

local function awaitReports(name)
    for i = 1, 100 do
        local complete = true
        for _, report in pairs(reports) do
            if report.ok == nil then complete = false end
        end
        if complete then break end
        Wait(100)
    end
    for id, report in pairs(reports) do
        assert(report.ok, ('failed %s for peer %s'):format(name, id))
    end
end

local function checkMotion(players, step)
    sequence, reports = sequence + 1, {}
    for i, point in ipairs(step.points) do
        if point[5] then
            local driver, viewer = players[i], players[3 - i]
            local object, carId = participant(driver, point)
            reports[viewer] = {stage = step.name, travel = step.travel, object = object, carId = carId}
            TriggerClientEvent('fogProbe:track', viewer, sequence, driver, object, carId)
            TriggerClientEvent('fogProbe:drive', driver, step.travel, step.points[3 - i])
        end
    end
    awaitReports(step.name .. ' movement')
    for i, point in ipairs(step.points) do
        if point[5] then
            local report = reports[players[3 - i]]
            local destination = {point[1], point[2] + step.travel, point[3], point[4], point[5]}
            local object, carId = participant(players[i], destination)
            assert(object == report.object and carId == report.carId, 'driver or car changed during movement')
        end
    end
end

local function check(players, plan)
    for index, step in ipairs(plan) do
        sequence, reports = sequence + 1, {}
        SetConvar('sv_enableFogOfWar', tostring(step.enabled))
        for i, id in ipairs(players) do
            local target = plan ~= stages and step.points[3 - i] or nil
            local previous = plan[index - 1]
            local appearance = step.enabled and previous and previous.expected[i] == 0 and step.expected[i] == 10
            reports[id] = {stage = step.name, appearance = appearance}
            TriggerClientEvent('fogProbe:move', id, step.points[i], target or false, appearance and players[3 - i] or false)
        end
        if step.push then TriggerClientEvent('fogProbe:push', players[1], step.push) end
        Wait(3500)
        for i, id in ipairs(players) do
            local other = players[3 - i]
            local object, carId = participant(other, step.points[3 - i])
            reports[id].expected = step.expected[i]
            reports[id].vehicle = carId > 0
            TriggerClientEvent('fogProbe:check', id, sequence, step.name, other, object, carId)
        end
        awaitReports(step.name)
        if step.travel then checkMotion(players, step) end
    end
end

local function restore()
    if not busy then return end
    SetConvar('sv_enableFogOfWar', 'true')
    TriggerClientEvent('fogProbe:restore', -1)
    busy, reports = false, {}
end

local function run(source, plan)
    if source ~= 0 or busy then return end
    local players = GetPlayers()
    if #players ~= 2 or GetConvar('sv_enableFogOfWar', '') ~= 'true' then
        print('FOG|requires two spawned players and sv_enableFogOfWar true')
        return
    end
    for i, id in ipairs(players) do
        local ped = GetPlayerPed(id)
        if ped == 0 or GetVehiclePedIsIn(ped, false) ~= 0 then
            print('FOG|requires both players on foot')
            return
        end
        players[i] = tonumber(id)
    end
    busy = true
    print('FOG|start')
    CreateThread(function()
        local ok, err = pcall(check, players, plan)
        restore()
        print(ok and 'FOG|done' or ('FOG|failure|' .. tostring(err)))
    end)
end

RegisterCommand('fogtest', function(source) run(source, stages) end, true)
RegisterCommand('fogprops', function(source) run(source, props) end, true)
RegisterCommand('fogchase', function(source) run(source, chase) end, true)
AddEventHandler('onResourceStop', function(name)
    if name == GetCurrentResourceName() then restore() end
end)

print('FOG|ready')
