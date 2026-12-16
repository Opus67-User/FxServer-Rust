import subprocess
import sys
import tempfile
import time
from pathlib import Path


SETUP = """
local function scenario(latent)
    local handlers, timers, replies = {}, {}, {}
    local TX_SERVER_MODE, TX_MENU_ENABLED = true, true
    local source, TX_ADMINS
    local ready, polls, resets = false, 0, 0
    local function RegisterNetEvent(name, fn) handlers[name] = fn end
    local AddEventHandler = RegisterNetEvent
    local function GetConvarBool() return latent end
    local function DoesPlayerExist(id) return id == 7 or id == 8 end
    local function GetPlayers() return {} end
    local function TriggerEvent() end
    local function SetTimeout(delay, fn)
        table.insert(timers, {delay, fn})
    end
    local function tick(delay)
        local batch = timers
        timers = {}
        for _, timer in ipairs(batch) do
            assert(timer[1] == delay)
            timer[2]()
        end
    end
    local function TriggerClientEvent(event, id, callback, status, data)
        if event == 'txcl:reAuth' then
            assert(id == -1 and not next(TX_ADMINS))
            resets = resets + 1
        elseif event == 'txcl:webpipe:resp' then
            local key = id .. '/' .. callback
            assert(not replies[key], 'duplicate ' .. key)
            if callback <= 2 then
                assert(status == 403 and data == '{}')
            else
                assert(callback == 3 and status == 200 and data == 'new-' .. id)
            end
            replies[key] = true
        end
    end
    local function TriggerLatentClientEvent(event, id, rate, ...)
        assert(latent and rate == 125000)
        TriggerClientEvent(event, id, ...)
    end
    local function __txAdminMenuRequest(id, method, path)
        if path == '/auth/self' then
            return function()
                return 200, json.encode({name = 'admin-' .. id, permissions = {'players.heal'}})
            end
        end
        local payload = (ready and 'new-' or 'old-') .. id
        return function()
            polls = polls + 1
            if ready then return 200, payload end
        end
    end
    local function install()
"""

CHECK = """
    end
    install()
    local function both(fn)
        for id = 7, 8 do
            source = id
            fn(id)
        end
    end
    local function login()
        both(handlers['txsv:checkIfAdmin'])
        tick(0)
        both(function(id) assert(TX_ADMINS[tostring(id)].username == 'admin-' .. id) end)
    end
    local function send(n)
        both(function(id)
            handlers['txsv:webpipe:req'](n, 'GET', '/player?mutex=current&netid=' .. id, {}, '')
        end)
    end
    login()
    send(1)
    send(2)
    tick(0)
    assert(polls == 4 and #timers == 4 and not next(replies))
    handlers['txAdmin:events:adminsUpdated']()
    assert(resets == 1)
    local delayed = timers
    timers = {}
    ready = true
    login()
    send(3)
    tick(0)
    assert(#timers == 0)
    timers = delayed
    tick(50)
    assert(polls == 6 and #timers == 0)
    local closed = 0
    both(function(id)
        assert(replies[id .. '/3'])
        for n = 1, 2 do
            if replies[id .. '/' .. n] then closed = closed + 1 end
        end
    end)
    return closed
end
print(('menu-update-ok direct=%d latent=%d'):format(scenario(false), scenario(true)))
"""


def run(binary, menu, expected):
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        resource = root / "resources" / "menu_probe"
        resource.mkdir(parents=True)
        (resource / "fxmanifest.lua").write_text(
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n"
        )
        (resource / "probe.lua").write_text(SETUP + menu + CHECK, encoding="utf-8")
        config = root / "server.toml"
        config.write_text(
            'bind = "127.0.0.1:0"\nresources_dir = "resources"\nstart_resources = ["menu_probe"]\n'
        )
        log = root / "probe.log"
        with log.open("wb") as output, subprocess.Popen(
            [binary, config], cwd=root, stdin=subprocess.DEVNULL,
            stdout=output, stderr=subprocess.STDOUT
        ) as process:
            try:
                deadline = time.monotonic() + 15
                while time.monotonic() < deadline:
                    data = log.read_text(errors="replace")
                    if "menu-update-ok" in data or process.poll() is not None:
                        break
                    time.sleep(0.05)
                marker = f"menu-update-ok direct={expected} latent={expected}"
                if marker not in data:
                    raise AssertionError(data)
                print(marker)
            finally:
                if process.poll() is None:
                    process.terminate()


if __name__ == "__main__":
    binary = Path(sys.argv[1]).resolve()
    menu = (Path(__file__).resolve().parents[1] / "tools/portable/monitor/menu.lua").read_text(
        encoding="utf-8"
    )
    reset = "    sessions, failed, TX_ADMINS = {}, {}, {}"
    if menu.count(reset) != 1:
        raise ValueError("Check the adminsUpdated reset before running this experiment")
    drain = """    for _, session in pairs(sessions) do
        for _, respond in ipairs(session.pending) do respond(403, '{}') end
    end
"""
    run(binary, menu, 0)
    run(binary, menu.replace(reset, drain + reset), 4)
