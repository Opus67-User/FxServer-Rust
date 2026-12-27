local callbacks = {}
local pack, unpack = table.pack, table.unpack

AddEventHandler('__cfx_internal:httpResponse', function(token, status, body, headers, failure)
    local finish = callbacks[token]
    if finish then
        callbacks[token] = nil
        finish(status, body, headers, failure)
    end
end)

function PerformHttpRequest(url, finish, method, data, headers, options)
    local follow = options == nil or options.followLocation == nil or options.followLocation
    local token = PerformHttpRequestInternalEx({
        url = url,
        method = method or 'GET',
        data = data or '',
        headers = headers or {},
        followLocation = follow,
    })
    if token == -1 then
        finish(0, nil, {}, 'Failure handling HTTP request')
        return
    end
    callbacks[token] = finish
end

function PerformHttpRequestAwait(url, method, data, headers, options)
    local result
    PerformHttpRequest(url, function(...) result = pack(...) end, method, data, headers, options)
    while result == nil do Wait(0) end
    local count = result.n
    while count > 0 and result[count] == nil do count = count - 1 end
    return unpack(result, 1, count)
end
