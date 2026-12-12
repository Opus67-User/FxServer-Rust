local waiter = ...
local wait, protected, raise = Citizen.Wait, pcall, error
local methods = {}
local metatable = { __index = methods }
local function new()
    return setmetatable({ state = 0, pending = {} }, metatable)
end

local function settle(self, state, value)
    if self.state ~= 0 then return self end
    self.state, self.value = state, value
    local callbacks = self.pending
    self.pending = nil
    for _, notify in ipairs(callbacks) do notify() end
    return self
end

function methods:resolve(value)
    if self.state ~= 0 then return self end
    if value == self then return self:reject('cannot resolve promise with itself') end
    if getmetatable(value) == metatable then
        value:next(function(result) self:resolve(result) end, function(err) self:reject(err) end)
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
function Citizen.Await(value)
    if value.state == 0 then
        local token, wake = waiter()
        value.pending[#value.pending + 1] = wake
        wait(token)
    end
    if value.state == 4 then raise(value.value, 2) end
    return value.value
end
