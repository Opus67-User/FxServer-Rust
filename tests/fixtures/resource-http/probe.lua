local function hex(value)
    if type(value) == 'table' then
        local pieces = {}
        for index = 1, #value do pieces[index] = ('%02x'):format(value[index]) end
        return table.concat(pieces)
    end
    return (value:gsub('.', function(byte) return ('%02x'):format(byte:byte()) end))
end

SetHttpHandler(function(request, response)
    if request.path == '/case' then
        local names = {}
        for key, value in pairs(request.headers) do
            if key:lower() == 'x-mixtest' or key:lower() == 'content-type' then
                names[#names + 1] = key .. '=' .. value
            end
        end
        table.sort(names)
        response.send(table.concat(names, '|'))
        return
    end
    if request.path == '/callback-registration' then
        request.setDataHandler(function(body)
            request.setCancelHandler(function() end)
            response.send(body)
        end)
        return
    end
    if request.path:find('cancel', 1, true) then
        request.setCancelHandler(function() print('HTTP-FIXTURE|canceled') end)
        request.setDataHandler(function() print('HTTP-FIXTURE|unexpected-body') end)
        print('HTTP-FIXTURE|cancel-armed')
        return
    end
    if request.path:find('pending', 1, true) then
        print('HTTP-FIXTURE|pending')
        return
    end
    if request.method == 'POST' then
        local binary = request.path:find('binary', 1, true) ~= nil
        local function data(body)
            response.writeHead(202, {['Content-Type'] = 'text/plain'})
            response.send(type(body) .. '|' .. hex(body))
        end
        if binary then request.setDataHandler(data, 'binary') else request.setDataHandler(data) end
        return
    end
    response.writeHead(201, {['Content-Type'] = 'text/plain', ['X-Fixture'] = 'headers',
        ['Set-Cookie'] = {'a=1', 'b=2'}})
    response.write(request.method .. '|' .. request.path .. '|')
    response.send(tostring(request.headers['x-fixture']) .. '|' .. tostring(request.address:match('127%.0%.0%.1') ~= nil))
end)
