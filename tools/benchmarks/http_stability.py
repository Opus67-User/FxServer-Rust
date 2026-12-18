import argparse
import hashlib
import http.client
import json
import math
import statistics
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack, closing, nullcontext
from dataclasses import replace
from pathlib import Path

import server_benchmark
from resource_performance import running
from startup_stream_benchmark import fixture, measure, request
from timer_benchmark import process_cycles


def percentiles(values):
    values = sorted(values)
    return [values[math.ceil(len(values) * q) - 1] for q in (0.50, 0.95, 0.99)]


def status(port, count, close, established=None, legacy_connect=False):
    data = []
    connection = (nullcontext(established) if established is not None
                  else closing(server_benchmark.loopback_http(port, timeout=10, legacy=legacy_connect)))
    with connection as conn:
        for _ in range(count):
            start = time.perf_counter_ns()
            if conn.sock is None:
                if established is not None:
                    raise RuntimeError("Lost an established HTTP connection")
                conn.connect()
            opened = time.perf_counter_ns()
            conn.request("GET", "/dynamic.json", headers={"Connection": "close"} if close else {})
            sent = time.perf_counter_ns()
            response = conn.getresponse()
            received = time.perf_counter_ns()
            body = response.read()
            done = time.perf_counter_ns()
            if response.status != 200 or response.will_close != close or json.loads(body)["clients"] != 0:
                raise RuntimeError("Unexpected status response or connection lifetime")
            times = (opened - start, sent - opened, received - sent, done - received, done - opened, done - start)
            data.append([round(ns / 1000, 1) for ns in times])
    return data


def measure_status(binaries, established, legacy_connect=False):
    with tempfile.TemporaryDirectory() as directory, ExitStack() as stack:
        root = Path(directory)
        fixture(root, "empty")
        servers = {p.stem: stack.enter_context(running(p, root, [], "empty"))[:2] for p in binaries}
        results = {}
        cases = [(1, True, 128), (8, True, 60), (1, False, 250), (8, False, 60)]
        if established:
            cases = [(1, False, 1024), (8, False, 128), (32, False, 32)]
        for workers, close, count in cases:
            key = f"{workers}-{'close' if close else 'keep'}"
            rows = results[key] = {p.stem: [] for p in binaries}
            with ExitStack() as sockets, ThreadPoolExecutor(workers) as pool:
                clients = {p.stem: [None] * workers for p in binaries}
                if established:
                    for name, (_, connection) in servers.items():
                        for index in range(workers):
                            client = server_benchmark.loopback_http(connection.port, timeout=10, legacy=legacy_connect)
                            sockets.callback(client.close)
                            client.connect()
                            clients[name][index] = client
                for i in range(17 if established else 9):
                    for binary in binaries if i % 2 == 0 else binaries[::-1]:
                        server, connection = servers[binary.stem]
                        initial = process_cycles(server.pid) if sys.platform == "win32" else None
                        start = time.perf_counter()
                        jobs = [pool.submit(status, connection.port, count, close, client, legacy_connect)
                                for client in clients[binary.stem]]
                        samples = [s for job in jobs for s in job.result()]
                        elapsed = time.perf_counter() - start
                        if i:
                            cycles = process_cycles(server.pid) - initial if initial is not None else None
                            fields = ["connect", "send", "headers", "read", "request", "total"]
                            row = {k: percentiles(col) for k, col in zip(fields, zip(*samples))}
                            row["req_s"] = round(len(samples) / elapsed)
                            if cycles is not None:
                                row["cycles"] = cycles // len(samples)
                            rows[binary.stem].append(row)
            for name, group in rows.items():
                print(key, name, {k: statistics.median(r[k] if k in ["req_s", "cycles"] else r[k][1]
                                                      for r in group) for k in group[0]}, flush=True)
        return results


def connection_memory(binary, root, size):
    import psutil

    with running(binary, root, [], "empty") as (proc, connection, _, _), ExitStack() as stack:
        process = psutil.Process(proc.pid)
        row = {}

        def sample(stage):
            time.sleep(0.15)
            memory = process.memory_full_info()
            for key in ("uss", "rss", "private"):
                if hasattr(memory, key):
                    row[f"{stage}_{key}_mib"] = getattr(memory, key) / 1048576

        sample("idle")
        clients = [stack.enter_context(closing(server_benchmark.loopback_http(connection.port, 5)))
                   for _ in range(64)]
        for stage, length in (("open", size), ("reused", 1)):
            for client in clients:
                previous = client.sock
                body = request(client, "GET", "/dynamic.json", headers={"X-Long": "x" * length})
                if client.sock is None or (stage == "reused" and client.sock is not previous):
                    raise RuntimeError("Lost a keep-alive connection")
                if json.loads(body)["clients"] != 0:
                    raise RuntimeError("Unexpected status response")
            sample(stage)
        return row


def measure_connection_memory(binaries):
    results = {}
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        fixture(root, "empty")
        for size in (1, 60000):
            rows = results[str(size)] = {p.stem: [] for p in binaries}
            for i in range(9):
                for binary in binaries if i % 2 == 0 else binaries[::-1]:
                    row = connection_memory(binary, root, size)
                    if i:
                        rows[binary.stem].append(row)
            for name, group in rows.items():
                print(size, name, {k: round(statistics.median(r[k] for r in group), 3) for k in group[0]}, flush=True)
    return results


def download(port, headers, name, digest):
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=20)
    try:
        body = request(conn, "GET", "/files/probe000/" + name, headers=headers)
        if hashlib.sha1(body).hexdigest() != digest:
            raise RuntimeError(f"Incorrect bytes for {name}")
        return len(body)
    finally:
        conn.close()


def measure_downloads(binaries):
    with tempfile.TemporaryDirectory() as directory, ExitStack() as stack, ThreadPoolExecutor(4) as pool:
        root = Path(directory)
        _, names, hashes = fixture(root, "many_streams")
        streams = root / "resources" / "probe000" / "stream"
        files = list(hashes)[:4]
        for index, name in enumerate(files):
            payload = bytes([index + 1]) * (8 * 1024 * 1024 + index)
            (streams / name).write_bytes(payload)
            hashes[name] = hashlib.sha1(payload).hexdigest()
        servers = {}
        for binary in binaries:
            proc, conn, _, _ = stack.enter_context(running(binary, root, list(names), "many_streams"))
            reply = request(conn, "POST", "/client", "method=initConnect&name=Perf&guid=42&protocol=12&gameName=gta5")
            headers = {"X-CitizenFX-Token": json.loads(reply)["token"]}
            servers[binary.stem] = proc, conn.port, headers
        rows = {p.stem: [] for p in binaries}
        for i in range(21):
            for binary in binaries if i % 2 == 0 else binaries[::-1]:
                proc, port, headers = servers[binary.stem]
                initial = process_cycles(proc.pid)
                start = time.perf_counter()
                jobs = [pool.submit(download, port, headers, name, hashes[name]) for name in files]
                size = sum(job.result() for job in jobs)
                elapsed = time.perf_counter() - start
                cycles = process_cycles(proc.pid) - initial
                if i:
                    rows[binary.stem].append(dict(ms=elapsed * 1000, mib_s=size / elapsed / 1048576,
                                                  mcycles=cycles / 1e6))
        for name, group in rows.items():
            print(name, {k: statistics.median(r[k] for r in group) for k in group[0]}, flush=True)
        return rows


KVP_INSERT_SETUP = """
local keys = {}
for i = 1, 1000 do keys[i] = ('new_%04d'):format(i) end
SetResourceKvpInt('checkpoint', 1)
local function insert(i)
    SetResourceKvpIntNoSync(keys[i], i)
    assert(GetResourceKvpInt(keys[i]) == i)
    return i
end
"""

KVP_UPDATE_SETUP = """
for i = 0, 127 do SetResourceKvpIntNoSync(('a%03d'):format(i), i) end
SetResourceKvpInt('b000', 1)
local function query()
    local handle = StartFindKvp('a')
    assert(handle >= 0 and FindKvp(handle) == 'a000')
    EndFindKvp(handle)
    return 1
end
query()
local function update(i)
    SetResourceKvpIntNoSync('a000', i)
    assert(GetResourceKvpInt('a000') == i)
    return i
end
"""

KVP_ROTATE_SETUP = KVP_UPDATE_SETUP + """
local keys = {}
for i = 0, 127 do keys[i] = ('a%03d'):format(i) end
local function rotate(i)
    local key = keys[(i - 1) % 128]
    SetResourceKvpIntNoSync(key, i)
    assert(GetResourceKvpInt(key) == i)
    return i
end
"""


LUA_PROBES = {
    **server_benchmark.PROBES,
    "general": server_benchmark.LuaWorkload(
        "1 + invoke(0x8E3222B7, 0, integer) + invoke(0x0B1BD08D, 0, integer)",
        iterations=5000,
        setup="local invoke = Citizen.InvokeNative\nlocal integer = Citizen.ResultAsInteger()\n",
    ),
    "freshwrites": server_benchmark.LuaWorkload("insert(i)", iterations=1000, setup=KVP_INSERT_SETUP),
    "rescan": server_benchmark.LuaWorkload("update(i) + query()", iterations=1000, setup=KVP_UPDATE_SETUP),
    "writes": server_benchmark.LuaWorkload("update(i)", iterations=1000, setup=KVP_UPDATE_SETUP),
    "rotatescan": server_benchmark.LuaWorkload("rotate(i) + query()", iterations=1000, setup=KVP_ROTATE_SETUP),
    "rotatewrites": server_benchmark.LuaWorkload("rotate(i)", iterations=1000, setup=KVP_ROTATE_SETUP),
    "entity": server_benchmark.LuaWorkload(
        "GetEntityHealth(0) + GetEntityType(0) + (IsEntityVisible(0) and 0 or 1) + GetEntitySpeed(0)",
        iterations=5000,
    ),
    "entitytable": server_benchmark.LuaWorkload(
        "1 + GetEntityHealth(raw) + GetEntityType(raw)",
        iterations=5000,
        setup="local raw = {__data=0}\n",
    ),
    "entitymeta": server_benchmark.LuaWorkload(
        "1 + GetEntityHealth(wrapped) + GetEntityType(wrapped)",
        iterations=5000,
        setup="local wrapped = setmetatable({}, {__data=function() return 0 end})\n",
    ),
    "entityrpc": server_benchmark.LuaWorkload(
        "(SetVehicleColours(0, 1, 2) and 0 or 1) + (SetVehicleBodyHealth(0, 995.5) and 0 or 1)",
        iterations=5000,
    ),
}


def measure_lua(binaries, native_iterations=None, cases=None):
    cases = cases or ("arithmetic", "simulation", "named", "hashed")
    probes = {name: LUA_PROBES[name] for name in cases}
    if native_iterations is not None:
        for name in probes.keys() & {"named", "hashed"}:
            probes[name] = replace(probes[name], iterations=native_iterations)
    rows = {p.stem: {name: [] for name in probes} for p in binaries}
    checksums = {}
    for i in range(12):
        for binary in binaries if i % 2 == 0 else binaries[::-1]:
            with tempfile.TemporaryDirectory() as directory, ExitStack() as stack:
                root = Path(directory)
                names = server_benchmark.write_fixtures(root, probes)
                server, _ = server_benchmark.launch(stack, binary, root, names, "unused-local-marker", False)
                for name in probes:
                    samples = server.lua_samples(name)
                    for _, checksum in samples:
                        if checksums.setdefault(name, checksum) != checksum:
                            raise RuntimeError(f"Different checksums for {name}")
                    rows[binary.stem][name].extend(samples)
    for name, group in rows.items():
        print(name, {k: statistics.median(r[0] for r in v) for k, v in group.items()}, flush=True)
    return rows


def measure_startup(binaries):
    results = {}
    with tempfile.TemporaryDirectory() as work:
        for case in ("discover32", "start32", "server_only32", "one_script", "one_stream"):
            prepared = fixture(Path(work) / case, case)
            samples = results[case] = {p.stem: [] for p in binaries}
            for i in range(49):
                for binary in binaries if i % 2 == 0 else binaries[::-1]:
                    sample = measure(binary, case, prepared, phases=True)
                    if i:
                        samples[binary.stem].append(sample)
            for name, group in samples.items():
                print(case, name, {k: statistics.median(r[k] for r in group) for k in group[0]}, flush=True)
    return results


def main():
    parser = argparse.ArgumentParser(description="Measure HTTP timings, Lua controls and Windows pack downloads")
    parser.add_argument("output", type=Path)
    parser.add_argument("binaries", type=Path, nargs="+")
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--downloads", action="store_true")
    group.add_argument("--established", action="store_true", help="Reuse warmed connections across trials")
    group.add_argument("--legacy-connect", action="store_true", help="Use the original Python timed connect on Windows")
    group.add_argument("--connection-memory", action="store_true", help="Measure 64 live HTTP connections with psutil")
    group.add_argument("--lua-control", action="store_true", help="Repeat short Lua probes in isolated processes")
    group.add_argument("--startup", action="store_true", help="Separate readiness, connection and request times")
    parser.add_argument("--native-iterations", type=int, help="Override the named and hashed Lua batch size")
    parser.add_argument("--lua-cases", nargs="+", choices=LUA_PROBES,
                        help="Run selected Lua workloads in isolated processes")
    args = parser.parse_args()
    if args.downloads and sys.platform != "win32":
        parser.error("--downloads requires Windows process cycle counters")
    if args.lua_cases and not args.lua_control:
        parser.error("--lua-cases requires --lua-control")
    if args.native_iterations is not None and (not args.lua_control or args.native_iterations < 1):
        parser.error("--native-iterations requires --lua-control and a positive batch size")
    binaries = [p.resolve(strict=True) for p in args.binaries]
    if len(set(p.stem for p in binaries)) != len(binaries) or not __debug__:
        parser.error("Use distinct executable names and run without -O")
    if args.startup:
        results = measure_startup(binaries)
    elif args.lua_control:
        results = measure_lua(binaries, args.native_iterations, args.lua_cases)
    elif args.downloads:
        results = measure_downloads(binaries)
    elif args.connection_memory:
        results = measure_connection_memory(binaries)
    else:
        results = measure_status(binaries, args.established, args.legacy_connect)
    args.output.write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
