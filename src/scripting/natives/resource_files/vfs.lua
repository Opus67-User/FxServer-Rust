local handle, list, open, size, read, write, limit, close, change, metatables, native, collect = ...
local type, tostring, tonumber, error = type, tostring, tonumber, error
local setmetatable = setmetatable
local select, pairs, pack, unpack = select, pairs, table.pack, table.unpack
local concat, tointeger, min, print = table.concat, math.tointeger, math.min, print
local files = setmetatable({}, {__mode = 'k'})
local directories = setmetatable({}, {__mode = 'k'})
local fileMethods, dirMethods = {}, {}
local io = {}
_ENV.io = io

local function argument(name, index, message)
    error(("bad argument #%d to '%s' (%s)"):format(index, name, message), 0)
end

local function text(name, index, value, absent)
    if type(value) == 'number' then return tostring(value) end
    if type(value) ~= 'string' then
        argument(name, index, 'string expected, got ' .. (absent and 'no value' or type(value)))
    end
    return value
end

local function integer(name, index, value)
    local result = tointeger(value)
    if not result then
        if tonumber(value) then argument(name, index, 'number has no integer representation') end
        argument(name, index, 'number expected, got ' .. type(value))
    end
    return result
end

local function failure(path)
    return nil, (path and path .. ': ' or '') .. 'No such file or directory', 2
end

local os = {}
_ENV.os = os

local function changed(operation, message, code, from, to)
    local ok, exists = change(operation, from, to)
    if ok then return true end
    local path = to and from .. ' -> ' .. to or from
    if exists then message = 'Directory already exists.' end
    return nil, path .. ': ' .. message, code
end

function os.remove(...)
    local path = text('remove', 1, (...), select('#', ...) == 0)
    return changed('remove', 'Permission denied', 13, path)
end

function os.rename(...)
    local from, to = ...
    from = text('rename', 1, from, select('#', ...) == 0)
    to = text('rename', 2, to, select('#', ...) < 2)
    return changed('rename', 'Permission denied', 13, from, to)
end

function os.createdir(...)
    local path = text('createdir', 1, (...), select('#', ...) == 0)
    return changed('createdir', 'Failed to create directory', 1, path)
end

local function displayFile(h)
    return files[h] and 'file (<pointer>)' or 'file (closed)'
end

local function displayDirectory(h)
    local entries = directories[h]
    if not entries then return 'directory (closed)' end
    return #entries == 0 and '' or concat(entries, '\n') .. '\n'
end

local fileFields = {__name = 'FILE*', __tostring = native(displayFile), __gc = collect}
local dirFields = {__name = 'DIRECTORY*', __tostring = native(displayDirectory), __gc = collect}
local fileMeta = setmetatable({}, {__index = fileFields, __metatable = {}})
local dirMeta = setmetatable({}, {__index = dirFields, __metatable = {}})
fileFields.__index, fileFields.__metatable = fileMeta, fileMeta
dirFields.__index, dirFields.__metatable = dirMeta, dirMeta

local function directory(entries)
    if not entries then return nil end
    local h = handle(dirMeta, displayDirectory, true)
    metatables[h] = dirMeta
    directories[h] = entries
    return h
end

function dirMethods:lines()
    if not directories[self] then error("calling 'lines' on bad self (directory is closed)", 0) end
    local i = 0
    return function()
        local entries = directories[self]
        i = i + 1
        if entries and entries[i] then return entries[i] end
    end
end

function dirMethods:close()
    directories[self] = false
    return true
end

function io.popen(command, mode)
    if mode ~= nil and mode ~= 'r' then return nil end
    local entries = directory(list(command, false))
    if entries then return entries end
    return nil, command .. ': No such file or directory', 2
end

function io.readdir(...)
    local path = text('readdir', 1, (...), select('#', ...) == 0)
    return directory(list(path, true))
end

local function checked(h, name, absent)
    local state = files[h]
    if state == nil then
        local got = absent and 'no value' or directories[h] and 'DIRECTORY*' or type(h)
        argument(name, 1, 'FILE* expected, got ' .. got)
    end
    if not state then error('attempt to use a closed file', 0) end
    return state
end

local function closed()
    local h = handle(fileMeta, displayFile, false)
    metatables[h] = fileMeta
    files[h] = false
    return h
end

io.stdin, io.stdout, io.stderr = closed(), closed(), closed()

function io.open(...)
    local path, mode = ...
    path = text('open', 1, path, select('#', ...) == 0):match('^[^%z]*')
    mode = mode == nil and 'r' or text('open', 2, mode)
    local count = 0
    for _, state in pairs(files) do
        if state then count = count + 1 end
    end
    if count >= 128 then return nil, path .. ': Too many open files', 24 end
    local file, writable = open(path, mode:find('[wa+]') ~= nil)
    if not file then return failure(path) end
    local h = handle(fileMeta, displayFile, false)
    metatables[h] = fileMeta
    files[h] = {file = file, position = 0, writable = writable, append = mode:find('a') ~= nil}
    return h
end

function io.type(...)
    if select('#', ...) == 0 then argument('type', 1, 'value expected') end
    local h = ...
    if files[h] == nil then return nil end
    return files[h] and 'file' or 'closed file'
end

function io.close(...)
    local h = ...
    close(checked(h, 'close', select('#', ...) == 0).file)
    files[h] = false
    return true
end

fileMethods.close = io.close

function fileMethods:flush()
    local state = checked(self, 'flush')
    if not state.writable or not size(state.file) then return failure() end
    return true
end

function fileMethods:setvbuf(...)
    checked(self, 'setvbuf')
    local mode = text('setvbuf', 1, (...), select('#', ...) == 0)
    if mode ~= 'no' and mode ~= 'full' and mode ~= 'line' then
        argument('setvbuf', 1, "invalid option '" .. tostring(mode) .. "'")
    end
    return true
end

function fileMethods:seek(whence, offset)
    local state = checked(self, 'seek')
    if whence == nil then whence = 'cur' end
    local pos
    if whence == 'set' then pos = 0
    elseif whence == 'cur' then pos = state.position
    elseif whence == 'end' then pos = size(state.file)
    else argument('seek', 1, "invalid option '" .. tostring(whence) .. "'") end
    if not pos then return failure() end
    state.position = (pos + (offset == nil and 0 or integer('seek', 2, offset))) & 0xffffffff
    return state.position
end

local function number(state)
    local s
    while true do
        s = read(state.file, state.position, 256)
        if not s or #s == 0 then return nil end
        local space = s:match('^%s*()') - 1
        if space == 0 then break end
        state.position = state.position + space
    end
    local hex = s:find('^[+-]?0[xX]')
    local body = s:match(hex and '^[+-]?0[xX]%x*%.?%x*' or '^[+-]?%d*%.?%d*')
    local power = s:sub(#body + 1):match(hex and '^[pP][+-]?%d*' or '^[eE][+-]?%d*')
    local value = body .. (power or '')
    state.position = state.position + #value
    return tonumber(value)
end

local function single(state, format, index)
    local count, kind
    if type(format) == 'number' then
        count = integer('read', index, format)
        if count == 0 then
            if (size(state.file) or 0) > state.position then return 0 end
            return nil
        end
        if count < 0 then count = limit end
        count = min(limit, count)
    else
        kind = text('read', index, format):match('^%*?(.)')
        if kind == 'n' then return number(state) end
        if kind == 'a' then count = limit
        elseif kind ~= 'l' and kind ~= 'L' then argument('read', index, 'invalid format') end
    end
    local bytes = read(state.file, state.position, count)
    if not bytes or (#bytes == 0 and kind ~= 'a') then return nil end
    state.position = state.position + #bytes
    if kind == 'l' and bytes:sub(-1) == '\n' then return bytes:sub(1, -2) end
    return bytes
end

function fileMethods:read(...)
    local state = checked(self, 'read')
    local count = select('#', ...)
    if count == 0 then return single(state, 'l', 1) end
    if count == 1 then return single(state, (...), 1) end
    local results, n, zeros = {}, 0, 0
    for i = 1, count do
        local format = select(i, ...)
        local value = single(state, format, i)
        if format == 0 and value then
            zeros = zeros + 1
        else
            n = n + 1
            results[n] = value
        end
        if value == nil then break end
    end
    if zeros == 0 then return unpack(results, 1, n) end
    local values = pack(select(count - zeros + 1, ...))
    for i = 1, n do values[zeros + i] = results[i] end
    return unpack(values, 1, zeros + n)
end

function fileMethods:lines()
    checked(self, 'lines')
    return function()
        if not files[self] then return end
        local value = fileMethods.read(self)
        if value then return value end
    end
end

function fileMethods:write(...)
    local state = checked(self, 'write')
    local values = pack(...)
    if values.n == 0 then return self end
    for i = 1, values.n do
        values[i] = text('write', i, values[i])
    end
    local position
    if not state.append then position = state.position end
    local offset = write(state.file, position, concat(values))
    if not offset then return failure() end
    state.position = offset
    return self
end

local stdin = io.stdin
function io.lines()
    return function()
        if files[stdin] then return fileMethods.read(stdin) end
    end
end

function io.write(...)
    print(...)
end

function io.flush()
    return failure()
end

function io.tmpfile()
    return failure()
end

for name, method in pairs(fileMethods) do fileFields[name] = native(method) end
for name, method in pairs(dirMethods) do dirFields[name] = native(method) end
