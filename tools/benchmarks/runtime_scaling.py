import argparse
import json
import re
import tempfile
import threading
import time
from contextlib import ExitStack
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from statistics import median

import server_benchmark as benchmark
from resource_performance import running
from startup_scaling import startup


class Endpoint(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    disable_nagle_algorithm = True

    def setup(self):
        super().setup()
        self.server.connections += 1

    def do_GET(self):
        self.send_response_only(200)
        self.send_header("Content-Length", "2")
        self.end_headers()
        self.wfile.write(b"ok")


SCRIPT = """
local function measure(label, callback)
    for batch = 1, 10 do
        Wait(0)
        print('BENCH_BEGIN')
        callback()
        print('BENCH_END=' .. label)
    end
end

CreateThread(function()
    Wait(200)
    for i = 1, 40 do
        local start = GetGameTimer()
        Wait(20)
        print('BENCH_LATE=' .. (GetGameTimer() - start - 20))
    end
    local reports = 0
    AddEventHandler('benchReport', function(total)
        assert(total == 10000)
        reports = reports + 1
    end)
    for _, count in ipairs({1, 4, 16}) do
        local name = 'bench' .. count
        TriggerEvent('benchReset')
        measure('events' .. count, function()
            for i = 1, 1000 do TriggerEvent(name) end
        end)
        reports = 0
        TriggerEvent('benchCollect')
        assert(reports == count)
    end
    json.setoption('decoder_preset', 'extended')
    local input = '[NaN,' .. string.rep('{"n":1.25,"ok":true,"x":null},', 128) .. '0]'
    measure('json', function()
        for i = 1, 50 do
            local a = json.decode(input)
            assert(a[1] ~= a[1] and a[129].n == 1.25 and a[130] == 0)
        end
    end)
    measure('file', function()
        for i = 1, 16 do
            local data = LoadResourceFile('probe000', 'asset.bin')
            assert(#data == 1048576 and data:byte(-1) == 255 and data:byte(1) == 0)
        end
    end)
    local completed = 0
    local function request()
        PerformHttpRequest('http://127.0.0.1:PORT/', function(status, body)
            assert(status == 200 and body == 'ok')
            completed = completed + 1
            if completed < 32 then request() else print('BENCH_END=http') end
        end)
    end
    print('BENCH_BEGIN')
    request()
end)
"""


def fixture(root, port):
    names, _ = startup(root, 512, 128, False)
    for index in range(16):
        directory = root / "resources" / names[index]
        handlers = """
local hits = 0
AddEventHandler('benchReset', function() hits = 0 end)
AddEventHandler('benchCollect', function()
    if hits ~= 0 then TriggerEvent('benchReport', hits) end
end)
"""
        handlers += "".join(
            f"AddEventHandler('bench{count}', function() hits = hits + 1 end)\n"
            for count in (1, 4, 16) if index < count
        )
        if index == 0:
            handlers += SCRIPT.replace("PORT", str(port))
            (directory / "asset.bin").write_bytes(bytes(range(256)) * 4096)
        (directory / "unit000.lua").write_text(handlers)
    return names


def capture(proc):
    rows = {}
    late = []
    for line in proc.stdout:
        now = time.perf_counter_ns()
        if b"BENCH_BEGIN" in line:
            start = now
        elif match := re.search(rb"BENCH_LATE=(-?\d+)", line):
            late.append(int(match[1]))
        elif match := re.search(rb"BENCH_END=(\w+)", line):
            name = match[1].decode()
            rows.setdefault(name, []).append((now - start) / 1e6)
            if name == "http":
                break
        elif b"error" in line.lower() or b"failed" in line.lower():
            raise RuntimeError(line)
    assert len(late) == 40 and rows.keys() == {"events1", "events4", "events16", "json", "file", "http"}
    for name, samples in rows.items():
        assert len(samples) == (1 if name == "http" else 10)
    refresh = []
    for _ in range(5):
        start = time.perf_counter_ns()
        proc.stdin.write(b"refresh\n")
        proc.stdin.flush()
        for line in proc.stdout:
            if b"Refreshed resources." in line:
                refresh.append((time.perf_counter_ns() - start) / 1e6)
                break
    assert len(refresh) == 5
    return {**{k: median(v[-9:]) for k, v in rows.items()},
            "refresh": median(refresh[1:]), "wake_p95": sorted(late)[37]}


def isolated(binary):
    setup = """
local hits = 0
AddEventHandler(resource, function() hits = hits + 1 end)
local function fire()
    TriggerEvent(resource)
    return 1
end
"""
    probes = {"empty": benchmark.LuaWorkload("fire()", iterations=1000, setup=setup,
                                             finish="assert(hits == 1000)\n")}
    probes["resourcepath"] = benchmark.LuaWorkload(
        "(GetResourcePath(resource) == expected and 1 or 0)",
        iterations=5000,
        setup="local expected = assert(GetResourcePath(resource))\n",
    )
    for label, size in (("resident", 1024), ("scan", 2048), ("mixed", 2048)):
        setup = f"""
local keys = {{}}
for i = 1, {size} do
    keys[i] = 'k' .. i
    SetResourceKvpIntNoSync(keys[i], 1)
end
FlushResourceKvp()
for i = 1, {size} do assert(GetResourceKvpInt(keys[i]) == 1) end
"""
        operation = f"GetResourceKvpInt(keys[1+(i-1)%{size}])"
        if label == "mixed":
            setup += """
local function read(i)
    if i % 512 == 0 then SetResourceKvpIntNoSync('write', i) end
    if i % 4 == 0 then return GetResourceKvpInt(keys[i // 4]) end
    return GetResourceKvpInt(keys[1 + i % 512])
end
"""
            operation = "read(i)"
        probes[label] = benchmark.LuaWorkload(operation, iterations=8192, setup=setup)
    with tempfile.TemporaryDirectory() as temp, ExitStack() as stack:
        root = Path(temp)
        resources = benchmark.write_fixtures(root, probes)
        server, _ = benchmark.launch(stack, binary, root, resources, "unused-local-marker", False)
        result = {}
        for label in probes:
            rows = server.lua_samples(label)
            assert all(value == probes[label].iterations for _, value in rows)
            result[label] = median(ms for ms, _ in rows)
        return result


def main():
    parser = argparse.ArgumentParser(description="Compare two Windows release builds on 512 resources")
    parser.add_argument("output", type=Path)
    parser.add_argument("binaries", type=Path, nargs=2)
    parser.add_argument("--rounds", type=int, default=5)
    args = parser.parse_args()
    binaries = [p.resolve(strict=True) for p in args.binaries]
    data = {p.stem: [] for p in binaries}
    if not __debug__ or len(data) != 2 or args.rounds < 1:
        parser.error("Use two distinct executable names and positive rounds, without -O")
    with ThreadingHTTPServer(("127.0.0.1", 0), Endpoint) as server, tempfile.TemporaryDirectory() as temp:
        server.connections = 0
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(temp)
        names = fixture(root, server.server_port)
        try:
            for index in range(args.rounds):
                for binary in binaries if index % 2 == 0 else binaries[::-1]:
                    connections = server.connections
                    with running(binary, root, names, "runtime") as (proc, _, pool, row):
                        row.update(pool.submit(capture, proc).result(timeout=45))
                        row["connections"] = server.connections - connections
                    row.update(isolated(binary))
                    data[binary.stem].append(row)
                    args.output.write_text(json.dumps(data, indent=2) + "\n")
                    print(binary.stem, index + 1, row, flush=True)
        finally:
            server.shutdown()


if __name__ == "__main__":
    main()
