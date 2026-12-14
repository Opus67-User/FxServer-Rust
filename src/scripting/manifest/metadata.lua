
local record, globals = AddMetaData, _G
local type, ipairs, setmetatable = type, ipairs, setmetatable

setmetatable(globals, {
    __index = function(_, key)
        return function(value)
            local entry = key
            if type(value) == "table" then
                if key:sub(-1) == "s" then entry = key:sub(1, -2) end
                for _, item in ipairs(value) do record(entry, item) end
            else
                record(entry, value)
            end
            return function(extra)
                record(entry .. "_extra", globals.json.encode(extra))
            end
        end
    end
})
