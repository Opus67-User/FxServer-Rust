local waiter = ...
local wait, protected, raise = Citizen.Wait, pcall, error
local methods = {}
local metatable = { __index = methods }
local function new(init)
    local mt = type(init) == 'table' and getmetatable(init)
    if type(init) == 'function' or (mt and type(mt.__call) == 'function') then
        local d = new()
        local ok, err = protected(init, d)
        if not ok then d:reject(err) end
        return d
    end
    return setmetatable({ state = 0, pending = {} }, metatable)
end

local function settle(self, state, value)
    if self.state ~= 0 or self.adopting then return self end
    self.state, self.value = state, value
    local callbacks = self.pending
    self.pending = nil
    for _, notify in ipairs(callbacks) do notify() end
    return self
end

function methods:resolve(value)
    if self.state ~= 0 or self.adopting then return self end
    if value == self then return self:reject('cannot resolve promise with itself') end
    if getmetatable(value) == metatable then
        self.adopting = true
        value:next(function(v)
            self.adopting = nil
            self:resolve(v)
        end, function(e)
            self.adopting = nil
            self:reject(e)
        end)
        return self
    end
    return settle(self, 3, value)
end

function methods:reject(value)
    return settle(self, 4, value)
end

function methods:next(success, failure)
    local child = new()
    local function notify()
        local callback = success
        if self.state == 4 then callback = failure end
        if not callback then
            settle(child, self.state, self.value)
            return
        end
        local ok, value = protected(callback, self.value)
        if ok then child:resolve(value) else child:reject(value) end
    end
    if self.state == 0 then
        self.pending[#self.pending + 1] = notify
    else
        notify()
    end
    return child
end

promise = { new = new }

function promise.all(items)
    local d, values, left, failed = new(), {}, #items, false
    if left == 0 then return d:resolve(values) end
    for i = 1, left do
        local function collect(v)
            values[i] = v
            left = left - 1
            if left == 0 then
                if failed then d:reject(values) else d:resolve(values) end
            end
            return v
        end
        items[i]:next(collect, function(e)
            failed = true
            return collect(e)
        end)
    end
    return d
end

function promise.map(items, fn)
    local d, values = new(), {}
    local function step(i)
        if i > #items then
            d:resolve(values)
            return
        end
        fn(items[i]):next(function(v)
            table.insert(values, v)
            step(i + 1)
        end, function(e) d:reject(e) end)
    end
    step(1)
    return d
end

function promise.first(items)
    local d = new()
    for _, item in ipairs(items) do
        item:next(function(v) d:resolve(v) end, function(e) d:reject(e) end)
    end
    return d
end
function Citizen.Await(value)
    if value.state == 0 then
        local token, wake = waiter()
        value.pending[#value.pending + 1] = wake
        wait(token)
    end
    if value.state == 4 then raise(value.value, 2) end
    return value.value
end
