    local asset = assets[path:match('^[^?]+')]
    if method == 'GET' and asset then
        local types = {
            js = 'application/javascript', css = 'text/css', svg = 'image/svg+xml',
            png = 'image/png', woff2 = 'font/woff2', json = 'application/json'
        }
        local data = LoadResourceFile(GetCurrentResourceName(), asset)
        return cb({
            status = data and 200 or 404,
            body = data or '',
            headers = {['Content-Type'] = types[asset:match('%.(%w+)$')]}
        })
    end
