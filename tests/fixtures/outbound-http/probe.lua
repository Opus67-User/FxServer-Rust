local host = GetConvar('outbound_probe_url', '')
local refused = GetConvar('outbound_refused_url', '')
local raw = Citizen.InvokeNative
local integer = Citizen.ResultAsInteger()
local own = GetCurrentResourceName()

local function hex(text)
    if type(text) ~= 'string' then return tostring(text) end
    return (text:gsub('.', function(byte) return ('%02x'):format(byte:byte()) end))
end

if own == 'outbound_stop' then
    PerformHttpRequest(host .. '/slow', function() print('OUTBOUND|stopped-callback') end)
    print('OUTBOUND|slow-queued')
    return
end

local function record(tag, status, body, headers, err)
    local repeat_values = headers['x-repeat'] or headers['X-Repeat']
    if type(repeat_values) == 'table' then repeat_values = table.concat(repeat_values, ',') end
    print(('OUTBOUND|%s|%d|%s|%s|%s|%s'):format(tag, status, hex(body),
        tostring(repeat_values), tostring(headers['location'] or headers['Location']),
        err and (tag == 'http-error' and hex(err) or (#err == 0 and 'empty' or 'present')) or 'nil'))
end

local waiting = {}
AddEventHandler('__cfx_internal:httpResponse', function(token, status, body, headers, err)
    if waiting[token] then
        local label = waiting[token]
        waiting[token] = nil
        record(label, status, body, headers, err)
    end
end)

CreateThread(function()
    local headers = {['x-probe'] = 'client'}
    local status, body, response_headers, err = PerformHttpRequestAwait(host .. '/redirect', 'GET', '', headers)
    record('follow-redirect', status, body, response_headers, err)
    status, body, response_headers, err = PerformHttpRequestAwait(host .. '/redirect', 'GET', '', headers, {followLocation = false})
    record('keep-redirect', status, body, response_headers, err)
    status, body, response_headers, err = PerformHttpRequestAwait(host .. '/echo', 'POST', 'A\0B', headers)
    record('post-binary', status, body, response_headers, err)
    status, body, response_headers, err = PerformHttpRequestAwait(host .. '/failure', 'GET')
    record('http-error', status, body, response_headers, err)
    status, body, response_headers, err = PerformHttpRequestAwait(refused, 'GET')
    record('connection-error', status, body, response_headers, err)
    local payload = ('{"url":"%s/binary"}'):format(host)
    local token = raw(0x8E8CC653, payload, #payload, integer)
    assert(type(token) == 'number' and token >= 0)
    waiting[token] = 'json-hash'
    local until_time = GetGameTimer() + 8000
    while waiting[token] and GetGameTimer() < until_time do Wait(0) end
    assert(not waiting[token])
    token = PerformHttpRequestInternalEx({url = host .. '/binary'})
    assert(type(token) == 'number' and token >= 0)
    waiting[token] = 'object-native'
    until_time = GetGameTimer() + 8000
    while waiting[token] and GetGameTimer() < until_time do Wait(0) end
    assert(not waiting[token])
    print('OUTBOUND|done')
end)
