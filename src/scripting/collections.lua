local create = ...
local next, rawlen, kind, select = next, rawlen, type, select
local concat, unpack, byte, sub = table.concat, table.unpack, string.byte, string.sub

table.create = create

function table.clone(source)
    local result = {}
    for key, value in next, source do result[key] = value end
    return result
end

function table.wipe(source)
    for key in next, source do source[key] = nil end
    return source
end

table.clear = table.wipe

function table.type(source)
    if kind(source) ~= 'table' then return nil end
    if next(source) == nil then return 'empty' end
    local size = rawlen(source)
    if size == 0 then return 'hash' end
    for key in next, source do
        if kind(key) ~= 'number' or key < 1 or key > size or key % 1 ~= 0 then return 'mixed' end
    end
    return 'array'
end

function string.strsplit(separators, text, limit)
    local split, result, start = {}, {}, 1
    for i = 1, #separators do split[byte(separators, i)] = true end
    for i = 1, #text do
        if limit and limit ~= 0 and #result + 1 >= limit then break end
        if split[byte(text, i)] then
            result[#result + 1] = sub(text, start, i - 1)
            start = i + 1
        end
    end
    result[#result + 1] = sub(text, start)
    return unpack(result)
end

function string.strjoin(separator, ...)
    return concat({...}, separator, 1, select('#', ...))
end
