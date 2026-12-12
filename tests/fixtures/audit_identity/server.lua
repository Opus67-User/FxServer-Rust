local notices = 0

RegisterConsoleListener(function(_, line)
    if line:find('-- [server notice: ', 1, true) then notices = notices + 1 end
end)

AddEventHandler('_cfx_internal:nucleusConnected', function(...)
    local host = GetConvar('web_baseUrl', '')
    print(('IDENTITY|registered|%d|%s|%s'):format(select('#', ...), tostring(host ~= ''),
        tostring(... == 'https://' .. host .. '/')))
    SetTimeout(10000, function() print(('IDENTITY|notices|%d'):format(notices)) end)
end)

AddEventHandler('playerConnecting', function(_, _, deferrals)
    local license = GetPlayerIdentifierByType(source, 'license:') ~= nil
    local steam = GetPlayerIdentifierByType(source, 'steam:') ~= nil
    local ip = GetPlayerIdentifierByType(source, 'ip:') ~= nil
    print(('IDENTITY|providers|%s|%s|%s'):format(tostring(license), tostring(steam), tostring(ip)))
    deferrals.handover({audit = {license = license, steam = steam, ip = ip, count = GetNumPlayerIdentifiers(source)}})
end)
