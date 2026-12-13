local function check(label, text)
    print("CHECK|" .. label .. "|" .. text:gsub("[\r\n\t]", "~"))
end

local function trace(label, level)
    check(label, debug.traceback(label, level))
end

local function missing()
    local x = nil
    return x.b
end

local function report(message)
    check("index", debug.traceback(message, 1))
    return message
end

local function fail()
    error("oops")
end

local function nested()
    local _, err = xpcall(fail, debug.traceback)
    check("nested", err)
end

local function recurse(n)
    if n == 0 then return debug.traceback("deep") end
    return "(" .. recurse(n - 1) .. ")"
end

function globalTrace() return debug.traceback("global") end
local alias = globalTrace
local function leaf() return debug.traceback("leaf") end
local function tail() return leaf() end

trace("main")
trace("zero", 0)
check("wrap", debug.traceback("entry", 2))
check("boundary", debug.traceback(nil, 3))
check("past", debug.traceback(nil, 4))
check("number", debug.traceback(42))
check("global", alias())
check("tail", tail())
check("load", assert(load('return debug.traceback("inner")', '=loaded', 't', _G))())
check("deep", recurse(23))
assert(pcall(nested))
xpcall(missing, report)
for i, level in ipairs({1.25, "1.25", false, {}, "bad", "3", -1}) do
    local ok, text = pcall(debug.traceback, "msg", level)
    check("level." .. i, tostring(ok) .. "|" .. text)
end

CreateThread(function()
    trace("thread")
    Wait(0)
    trace("resumed")
    xpcall(missing, report)
    SetTimeout(1, function()
        trace("timer")
        print("CHECK|DONE")
    end)
end)
