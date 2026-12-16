import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import psutil


ORIGINAL = """    for admin in pairs(TX_ADMINS) do
        TriggerClientEvent('txcl:plist:updatePlayer', tonumber(admin), tonumber(source), GetPlayerName(source))
    end"""

CANDIDATE = """    if not next(TX_ADMINS) then return end
    local id, name = tonumber(source), GetPlayerName(source)
    for admin in pairs(TX_ADMINS) do
        TriggerClientEvent('txcl:plist:updatePlayer', tonumber(admin), id, name)
    end"""

SETUP = """
local TX_SERVER_MODE, TX_MENU_ENABLED = true, true
local source, TX_ADMINS, handlers = '99', nil, {}
local function RegisterNetEvent(name, fn) handlers[name] = fn end
local AddEventHandler = RegisterNetEvent
local native = GetPlayerName
local calls, events, seen, value = 0, 0, {}, nil
local function GetPlayerName(id)
    assert(id == source)
    calls = calls + 1
    return value
end
local function TriggerClientEvent(event, target, id, ...)
    assert(event == 'txcl:plist:updatePlayer' and id == tonumber(source))
    assert(math.type(target) == 'integer' and TX_ADMINS[tostring(target)] and not seen[target])
    assert(select('#', ...) == 1 and (...) == value)
    seen[target] = true
    events = events + 1
end
"""

CHECK = """
local join = handlers.playerJoining
for n = 0, 8 do
    if n > 0 then TX_ADMINS[tostring(n)] = {username = 'admin' .. n, perms = {'perm' .. n}} end
    for i = 1, 3 do
        source = tostring(90 + i)
        value = i ~= 2 and 'name' .. i or nil
        calls, events, seen = 0, 0, {}
        join()
        assert(events == n and calls == EXPECTED)
        for j = 1, n do
            local account = TX_ADMINS[tostring(j)]
            assert(seen[j] and account.username == 'admin' .. j)
            assert(#account.perms == 1 and account.perms[1] == 'perm' .. j)
        end
    end
end
GetPlayerName = native
events = 0
TriggerClientEvent = function(_, target, id, name)
    events = events + target + id
end
local batches = 0
local function batch()
    for i = 1, 2000 do join() end
    batches = batches + 1
    if batches < 50 then
        SetTimeout(0, batch)
    else
        assert(events == 78000000)
        print('join-probe-ok')
    end
end
batch()
"""


def measure(binary, root, script):
    (root / "resources/joinprobe/probe.lua").write_text(script, encoding="utf-8")
    log = root / "probe.log"
    start = time.perf_counter()
    with log.open("wb") as output, subprocess.Popen(
        [binary, "server.toml"], cwd=root, stdin=subprocess.DEVNULL,
        stdout=output, stderr=subprocess.STDOUT,
    ) as process:
        try:
            stats = psutil.Process(process.pid)
            while True:
                data = log.read_text(errors="replace")
                elapsed = time.perf_counter() - start
                if "join-probe-ok" in data:
                    cpu = stats.cpu_times()
                    memory = stats.memory_info()
                    return elapsed, cpu.user + cpu.system, getattr(memory, "peak_wset", memory.rss)
                if elapsed > 20 or process.poll() is not None or "SCRIPT ERROR" in data:
                    raise AssertionError(data)
                time.sleep(0.01)
        finally:
            if process.poll() is None:
                process.terminate()


def main():
    menu = (Path(__file__).resolve().parents[1] / "tools/portable/monitor/menu.lua").read_text(
        encoding="utf-8"
    )
    if menu.count(CANDIDATE) != 1:
        raise ValueError("Review the playerJoining handler before comparing variants")
    scripts = {
        "original": SETUP + menu.replace(CANDIDATE, ORIGINAL) + CHECK.replace("EXPECTED", "n"),
        "candidate": SETUP + menu + CHECK.replace("EXPECTED", "math.min(n, 1)"),
    }
    results = {name: [] for name in scripts}
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        binary = shutil.copy2(Path(sys.argv[1]).resolve(), root)
        resource = root / "resources/joinprobe"
        resource.mkdir(parents=True)
        (resource / "fxmanifest.lua").write_text(
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n"
        )
        (root / "server.toml").write_text(
            'bind = "127.0.0.1:0"\nresources_dir = "resources"\nstart_resources = ["joinprobe"]\n'
        )
        for trial in range(4):
            for name in reversed(scripts) if trial % 2 else scripts:
                sample = measure(binary, root, scripts[name])
                results[name].append(sample)
                print(name, sample, flush=True)
    for name, samples in results.items():
        print(name, "median wall_s cpu_s working_set_bytes", *map(statistics.median, zip(*samples)))


if __name__ == "__main__":
    main()
