import os
import queue
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import psutil


CANDIDATE = """
local function PerformHttpRequestAwait(url, method, data, headers, options)
    local pending = promise.new()
    PerformHttpRequest(url, function(...)
        pending:resolve(table.pack(...))
    end, method, data, headers, options)
    local result = Citizen.Await(pending)
    return table.unpack(result, 1, result.n)
end
"""

WORK = """
CreateThread(function()
    local samples, done, previous, reordered = {}, 0, 0, false
    local last = GetGameTimer()
    for wave = 1, 2 do
        for id = wave * 50 - 49, wave * 50 do
            CreateThread(function()
                local r = table.pack(PerformHttpRequestAwait(base .. id))
                assert(r.n == 3 and r[1] == 200 and r[2] == 'ok' .. id, tostring(r.n) .. "/" .. tostring(r[1]) .. '/' .. tostring(r[4]) .. '/' .. tostring(r[2]))
                assert(r[3]['X-Probe'] == tostring(id) and r[4] == nil)
                reordered = reordered or id < previous
                previous, done = id, done + 1
            end)
        end
        repeat
            Wait(0)
            local now = GetGameTimer()
            samples[#samples + 1] = now - last
            last = now
        until done == wave * 50
    end
    assert(reordered)
    table.sort(samples)
    print(('PROBE_RESULT %d %d'):format(#samples, samples[math.ceil(#samples * .95)]))
    TriggerEvent('probe:finished')
    PerformHttpRequestAwait(base .. 'hold')
    print('PROBE_LATE')
end)
"""

CONTROL = """
local finished = false
AddEventHandler('probe:finished', function() finished = true end)
CreateThread(function()
    while not finished do Wait(100) end
    local code, _, _, err = PerformHttpRequestAwait(base .. 'ready')
    assert(code == 200, tostring(code) .. tostring(err))
    assert(StopResource('work'))
    Wait(100)
    assert(GetResourceState('work') == 'stopped')
    assert(PerformHttpRequestAwait(base .. 'release') == 200)
    Wait(500)
    print('PROBE_STOPPED')
end)
"""


class Endpoint(ThreadingHTTPServer):
    request_queue_size = 128


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        key = self.path[1:]
        if key == "ready":
            if not self.server.pending.wait(20):
                return
        elif key == "hold":
            self.server.pending.set()
            if not self.server.release.wait(20):
                return
        elif key == "release":
            self.server.release.set()
        else:
            self.server.ids.append(int(key))
            time.sleep(0.7 + (int(key) % 5) * 0.1)
        body = f"ok{key}".encode()
        try:
            self.send_response(200)
            self.send_header("X-Probe", key)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        except ConnectionError:
            if key != "hold":
                raise


def trial(root, server, mode):
    server.ids = []
    server.pending = threading.Event()
    server.release = threading.Event()
    base = f"local base = 'http://127.0.0.1:{server.server_port}/'\n"
    for name, script in [("work", (CANDIDATE if mode == "wake" else "") + WORK),
                         ("control", CONTROL)]:
        path = root / "resources" / name
        path.mkdir(parents=True, exist_ok=True)
        (path / "fxmanifest.lua").write_text(
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'server.lua'\n"
        )
        (path / "server.lua").write_text(base + script)
    (root / "probe.toml").write_text(
        'bind = "127.0.0.1:0"\nresources_dir = "resources"\n'
        'start_resources = ["work", "control"]\n'
    )
    lines = queue.Queue()
    start = time.perf_counter()
    with subprocess.Popen(
        [Path(sys.argv[1]).resolve(), "probe.toml"], cwd=root,
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
        text=True, errors="replace", env=dict(os.environ, NO_PROXY="127.0.0.1"),
    ) as child:
        def read():
            for line in child.stdout:
                lines.put(line.strip())
            lines.put("EOF")

        threading.Thread(target=read, daemon=True).start()
        process = psutil.Process(child.pid)
        history = []
        result = None
        try:
            while time.perf_counter() - start < 25:
                line = lines.get(timeout=25)
                history.append(line)
                if "PROBE_RESULT " in line:
                    cpu = process.cpu_times()
                    result = (line.split("PROBE_RESULT ")[1], time.perf_counter() - start,
                              cpu.user + cpu.system, process.memory_info().peak_wset)
                if "PROBE_STOPPED" in line:
                    if result and server.release.is_set() and sorted(server.ids) == list(range(1, 101)):
                        print(mode, *result, flush=True)
                        return
                    break
                if "PROBE_LATE" in line or "Lua thread failed" in line or line == "EOF":
                    break
        except queue.Empty:
            pass
        finally:
            if child.poll() is None:
                child.terminate()
            child.wait()
        raise RuntimeError(history[-15:])


if __name__ == "__main__":
    print("mode ticks p95_ms wall_s cpu_s peak_working_set_bytes")
    with Endpoint(("127.0.0.1", 0), Handler) as endpoint:
        threading.Thread(target=endpoint.serve_forever, daemon=True).start()
        try:
            for variant in ["poll", "wake", "wake", "poll", "poll", "wake"]:
                with tempfile.TemporaryDirectory() as directory:
                    trial(Path(directory), endpoint, variant)
        finally:
            endpoint.shutdown()
