import subprocess
import sys
import tempfile
import time
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
MONITOR = ROOT / "tools/portable/monitor"
SETUP = """
local function run(latent)
    local TX_SERVER_MODE, TX_MENU_ENABLED = true, true
    local source, TX_ADMINS
    local handlers, queue, replies, admins = {}, {}, {}, {}
    local accounts = {
        [7] = {name='Alice', permissions={'players.warn'}},
        [8] = {name='Bob', permissions={'players.heal'}}
    }
    local function RegisterNetEvent(name, fn) handlers[name] = fn end
    local AddEventHandler = RegisterNetEvent
    local function DoesPlayerExist(id) return accounts[id] ~= nil end
    local function GetPlayers() return {} end
    local function GetConvarBool() return latent end
    local function GetGameTimer() return 100 end
    local function SetTimeout(_, fn) table.insert(queue, fn) end
    local function TriggerEvent() end
    local function record(id, callback, status, body, headers)
        assert(callback == 1 and not replies[id])
        replies[id] = {status=status, body=body, mime=headers['Content-Type']}
    end
    local function TriggerClientEvent(event, id, ...)
        if event == 'txcl:setAdmin' then
            local name, perms = ...
            admins[id] = name and {name=name, permission=perms[1]}
        elseif event == 'txcl:webpipe:resp' then
            assert(not latent or not TX_ADMINS[tostring(id)])
            record(id, ...)
        end
    end
    local function TriggerLatentClientEvent(event, id, rate, ...)
        assert(latent and event == 'txcl:webpipe:resp' and rate == 125000)
        record(id, ...)
    end
    local revoked = false
    local function __txAdminMenuRequest(id, method, path)
        local account = accounts[id]
        if path == '/auth/self' then
            return function()
                if revoked and id == 7 then return 403, '{}' end
                return 200, json.encode(account)
            end
        end
        if method == 'GET' and path == '/history' then
            return function() return 200, '<main>' .. account.name .. '</main>', true end
        end
        assert(method == 'POST' and path == '/player/warn?mutex=current&netid=9')
        return function()
            if id == 7 then return 200, '{"ok":true}' end
            return 403, '{}'
        end
    end
    do
"""
CHECK = """
    end
    local function both(event, ...)
        for _, id in ipairs({7, 8}) do
            source = id
            handlers[event](...)
        end
    end
    local function finish()
        assert(#queue == 2)
        table.remove(queue)()
        table.remove(queue)()
        assert(#queue == 0)
    end
    both('txsv:checkIfAdmin')
    finish()
    for id, account in pairs(accounts) do
        assert(admins[id].name == account.name and admins[id].permission == account.permissions[1])
    end
    local request = 'txsv:webpipe:req'
    both(request, 1, 'GET', '/history', {}, '')
    finish()
    for id, account in pairs(accounts) do
        assert(replies[id].status == 200 and replies[id].mime == 'text/html; charset=utf-8')
        assert(replies[id].body == '<main>' .. account.name .. '</main>')
    end
    replies = {}
    both(request, 1, 'POST', '/player/warn?mutex=current&netid=9', {}, '{}')
    finish()
    assert(replies[7].status == 200 and replies[7].body == '{"ok":true}')
    assert(replies[8].status == 403 and replies[8].body == '{}')
    replies = {}
    both(request, 1, 'GET', '/history', {}, '')
    revoked, source = true, 7
    handlers['txsv:checkIfAdmin']()
    table.remove(queue)()
    finish()
    assert(not admins[7] and not TX_ADMINS['7'] and TX_ADMINS['8'].username == 'Bob')
    assert(replies[7].status == 403 and replies[7].body == '{}')
    assert(replies[8].status == 200 and replies[8].body == '<main>Bob</main>')
end
run(false)
run(true)
"""


def run(binary):
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        resource = root / "resources" / "isolation"
        resource.mkdir(parents=True)
        (resource / "fxmanifest.lua").write_text(
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'test.lua'\n"
        )
        marker = "txadmin-isolation-ok"
        script = "\n".join([
            SETUP, (MONITOR / "menu.lua").read_text(encoding="utf-8"), CHECK,
            (ROOT / "tests/fixtures/monitor_actions.lua").read_text(encoding="utf-8"),
            (MONITOR / "server.lua").read_text(encoding="utf-8"),
            "checkActions()", f"print('{marker}')",
        ])
        (resource / "test.lua").write_text(script, encoding="utf-8")
        config = root / "server.toml"
        config.write_text(
            'bind = "127.0.0.1:0"\nresources_dir = "resources"\nstart_resources = ["isolation"]\n'
        )
        log = root / "output.log"
        with log.open("wb") as output, subprocess.Popen(
            [binary, config], cwd=root, stdin=subprocess.DEVNULL,
            stdout=output, stderr=subprocess.STDOUT,
        ) as process:
            try:
                deadline = time.monotonic() + 15
                while True:
                    data = log.read_text(errors="replace")
                    if marker in data:
                        print("PASS simulated menu isolation (direct, latent) and monitor_actions")
                        return
                    if process.poll() is not None or time.monotonic() >= deadline:
                        raise AssertionError(data)
                    time.sleep(0.05)
            finally:
                if process.poll() is None:
                    process.terminate()


if __name__ == "__main__":
    run(Path(sys.argv[1]).resolve())
