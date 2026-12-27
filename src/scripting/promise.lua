local M = {}
local deferred = {}
deferred.__index = deferred
local setmetatable, getmetatable, ipairs, type, pcall, table_insert =
    setmetatable, getmetatable, ipairs, type, pcall, table.insert
local RESOLVED, REJECTED = 3, 4

local function isfunction(f)
    if type(f) == 'table' then
        local mt = getmetatable(f)
        return mt ~= nil and type(mt.__call) == 'function'
    end
    return type(f) == 'function'
end

local function settle(self, state, value)
    self.state, self.value = state, value
    local queue = self.queue
    self.queue = nil
    for i = 1, #queue do queue[i]() end
    return self
end

local function resolve(self, state, value)
    if self.state ~= 0 or self.adopting then return self end
    if state == REJECTED then return settle(self, state, value) end
    if value == self then return settle(self, REJECTED, 'cannot resolve promise with itself') end
    if getmetatable(value) ~= deferred then return settle(self, state, value) end
    self.adopting = true
    value:next(function(result)
        self.adopting = nil
        resolve(self, RESOLVED, result)
    end, function(reason)
        self.adopting = nil
        resolve(self, REJECTED, reason)
    end)
    return self
end






function deferred:resolve(value)
    return resolve(self, RESOLVED, value)
end

function deferred:reject(value)
    return resolve(self, REJECTED, value)
end

function M.new(options)
    if options and isfunction(options) then
        local d = M.new()
        local ok, err = pcall(options, d)
        if not ok then
            d:reject(err)
        end
        return d
    end

    local d
    d = {
        next = function(self, success, failure)
            local child = M.new()
            local function notify()
                local callback = d.state == REJECTED and failure or d.state == RESOLVED and success
                if not callback then return settle(child, d.state, d.value) end
                local ok, value = pcall(callback, d.value)
                return resolve(child, ok and RESOLVED or REJECTED, value)
            end

            local waiting = d.queue
            if waiting then waiting[#waiting + 1] = notify else notify() end

            return child
        end,
        state = 0,
        queue = {}
    }

    return setmetatable(d, deferred)


end

function M.all(args)
    local d = M.new()
    if #args == 0 then
        return d:resolve({})
    end
    local method = 'resolve'
    local pending = #args
    local results = {}

    local function synchronizer(i, resolved)
        return function(value)
            results[i] = value
            if not resolved then method = 'reject' end
            pending = pending - 1
            if pending == 0 then d[method](d, results) end
            return value
        end
    end

    for i = 1, pending do
        args[i]:next(synchronizer(i, true), synchronizer(i, false))
    end

    return d



end

function M.map(args, fn)
    local d = M.new()
    local results = {}
    local function donext(i)
        if i > #args then
            d:resolve(results)
            return
        end
        fn(args[i]):next(function(res)
            table_insert(results, res)
            donext(i + 1)
        end, function(err)
            d:reject(err)
        end)
    end
    donext(1)
    return d
end

function M.first(args)
    local d = M.new()
    for _, v in ipairs(args) do
        v:next(function(res)
            d:resolve(res)
        end, function(err)
            d:reject(err)
        end)
    end
    return d
end

promise = M
