local httpDispatch = {}
AddEventHandler('__cfx_internal:httpResponse', function(token, status, body, headers, errorData)
    local userCallback = httpDispatch[token]
    if userCallback then
        httpDispatch[token] = nil
        userCallback(status, body, headers, errorData)
    end
end)

function PerformHttpRequest(url, cb, method, data, headers, options)
    local follow = options == nil or options.followLocation == nil or options.followLocation

    local id = PerformHttpRequestInternalEx({
        url = url,
        method = method or 'GET',
        data = data or '',
        headers = headers or {},
        followLocation = follow
    })

    if id ~= -1 then
        httpDispatch[id] = cb

        return
    end

    cb(0, nil, {}, 'Failure handling HTTP request')




end

function PerformHttpRequestAwait(url, method, data, headers, options)
    local p = promise.new()
    PerformHttpRequest(url, function(...)
        p:resolve({...})
    end, method, data, headers, options)

    Citizen.Await(p)
    return table.unpack(p.value)
end
