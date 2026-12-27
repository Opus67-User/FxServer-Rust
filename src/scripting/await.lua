local AwaitSentinel, error = ...
local coroutine_running, coroutine_yield = coroutine.running, coroutine.yield

function Citizen.Await(promise)
    local coro = coroutine_running()
    assert(coro, 'Citizen.Await needs a thread, use CreateThread, SetTimeout or an event handler')

    if promise.state == 0 then
        local reattach = coroutine_yield(AwaitSentinel)
        promise:next(reattach, reattach)
        coroutine_yield()
    end

    if promise.state == 2 or promise.state == 4 then
        error(promise.value, 2)
    end

    return promise.value
end
