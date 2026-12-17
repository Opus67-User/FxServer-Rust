import argparse
import ctypes
import hashlib
import http.client
import json
import os
import re
import shutil
import statistics
import subprocess
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
from pathlib import Path

from resource_performance import (
    MANIFEST,
    fixture,
    peak_mib,
    process_cycles,
    request,
    running,
)
from startup_scaling import startup, streams


def reads(proc):
    counters = (ctypes.c_ulonglong * 6)()
    if not ctypes.windll.kernel32.GetProcessIoCounters(
        ctypes.c_void_p(int(proc._handle)), ctypes.byref(counters)
    ):
        raise ctypes.WinError()
    return counters[3]


def assets(binary, root, names, hashes, case, batches):
    with running(binary, root, names, case) as (proc, conn, _, row):
        reply = request(
            conn, "POST", "/client", "method=initConnect&name=Perf&guid=42&protocol=12&gameName=gta5"
        )
        headers = {"X-CitizenFX-Token": json.loads(reply)["token"]}
        config = "method=getConfiguration&resources=probe000"
        raw = request(conn, "POST", "/client", config, headers)
        assert (
            raw.endswith(b"\r\n")
            and {k: v["hash"] for k, v in json.loads(raw)["resources"][0]["streamFiles"].items()} == hashes
        )
        if case in ("config", "largeconfig"):
            times = []
            cpu = process_cycles(proc.pid)
            for _ in range(250):
                start = time.perf_counter()
                assert request(conn, "POST", "/client", config, headers) == raw
                times.append(1000 * (time.perf_counter() - start))
            row.update(
                mcycles=(process_cycles(proc.pid) - cpu) / 1e6,
                median_ms=statistics.median(times),
                p95_ms=sorted(times)[237],
            )
        else:
            samples = {}
            for n, same in [(1, True), (4, False), (8, True)] * batches:
                label = str(n)
                files = sorted(hashes)[: 1 if same else n] * (n if same else 1)
                barrier = threading.Barrier(n)

                def fetch(name, barrier=barrier):
                    c = http.client.HTTPConnection("127.0.0.1", conn.port, timeout=30)
                    try:
                        c.connect()
                        barrier.wait(timeout=10)
                        return request(c, "GET", "/files/probe000/" + name, headers=headers)
                    finally:
                        c.close()

                with ThreadPoolExecutor(n) as pool:
                    r = reads(proc)
                    cpu = process_cycles(proc.pid)
                    start = time.perf_counter()
                    bodies = list(pool.map(fetch, files))
                    samples.setdefault("ms_" + label, []).append((time.perf_counter() - start) * 1000)
                    samples.setdefault("mcycles_" + label, []).append((process_cycles(proc.pid) - cpu) / 1e6)
                    samples.setdefault("read_mib_" + label, []).append((reads(proc) - r) / 1048576)
                    for body, name in zip(bodies, files):
                        assert hashlib.sha1(body).hexdigest() == hashes[name]
                    del bodies
            row.update({name: statistics.median(values) for name, values in samples.items()})
        row["peak_after_mib"] = peak_mib(proc)
        return row


def warm_pack(binaries, root, rounds):
    names, hashes = fixture(root, "pack")
    servers = {}
    rows = {b.stem: [] for b in binaries}
    with ExitStack() as stack, ThreadPoolExecutor(8) as pool:
        for binary in binaries:
            proc, conn, _, _ = stack.enter_context(running(binary, root, names, "pack"))
            reply = request(
                conn, "POST", "/client", "method=initConnect&name=Perf&guid=42&protocol=12&gameName=gta5"
            )
            headers = {"X-CitizenFX-Token": json.loads(reply)["token"]}
            clients = []
            for _ in range(8):
                client = http.client.HTTPConnection("127.0.0.1", conn.port, timeout=30)
                stack.callback(client.close)
                request(client, "GET", "/info.json")
                clients.append((client, client.sock))
            servers[binary] = proc, headers, clients
        for i in range(rounds + 1):
            for binary in binaries if i % 2 == 0 else binaries[::-1]:
                proc, headers, clients = servers[binary]
                row = {}
                for count in (1, 4, 8):
                    files = sorted(hashes)[:4] if count == 4 else [min(hashes)] * count
                    initial = reads(proc)
                    cpu = process_cycles(proc.pid)
                    start = time.perf_counter()
                    jobs = [
                        pool.submit(request, client, "GET", "/files/probe000/" + name, None, headers)
                        for (client, _), name in zip(clients, files)
                    ]
                    bodies = [job.result() for job in jobs]
                    row[f"ms_{count}"] = (time.perf_counter() - start) * 1000
                    row[f"mcycles_{count}"] = (process_cycles(proc.pid) - cpu) / 1e6
                    row[f"read_mib_{count}"] = (reads(proc) - initial) / 1048576
                    assert all(sock and client.sock is sock for client, sock in clients)
                    for body, name in zip(bodies, files):
                        assert hashlib.sha1(body).hexdigest() == hashes[name]
                    del bodies, jobs, body
                if i:
                    rows[binary.stem].append(row)
    return rows


def host_fixture(root, count, managed, busy):
    names = [f"probe{i:03}" for i in range(count + 1)]
    for i, name in enumerate(names):
        directory = root / "resources" / name
        directory.mkdir(exist_ok=True, parents=True)
        if i and managed:
            file = "Starter.net.dll"
            shutil.copyfile(managed / file, directory / file)
        elif i:
            file = "test.js"
            (directory / file).write_text("setTimeout(()=>{throw Error('early')},120000)")
        else:
            file = "test.lua"
            (directory / file).write_text(
                "CreateThread(function() while true do Wait(0) end end)"
                if busy
                else "assert(GetCurrentResourceName())"
            )
        (directory / "fxmanifest.lua").write_text(MANIFEST + f"server_only 'yes'\nserver_script '{file}'\n")
    toml = (
        'bind="127.0.0.1:0"\nlocal_game=true\nresources_dir='
        + json.dumps(str(root / "resources"))
        + "\nstart_resources="
        + json.dumps(names)
    )
    if managed:
        digest = hashlib.sha256((managed / "Starter.net.dll").read_bytes()).hexdigest()
        toml += (
            "\n[managed]\nhost="
            + json.dumps(str(managed / "Host.exe"))
            + "\nassemblies={"
            + ",".join(f'{name}="{digest}"' for name in names[1:])
            + "}"
        )
    elif count:
        toml += "\nnode_executable=" + json.dumps(os.environ["NODE_EXECUTABLE"])
    return names, toml


def measure_hosts(binaries, root, names, toml, seconds, rows):
    with ExitStack() as stack:
        servers = {
            binary.stem: stack.enter_context(running(binary, root, names, "hosts", toml=toml))
            for binary in binaries
        }
        for _, connection, _, _ in servers.values():
            connection.close()
        time.sleep(0.2)
        cpu = {key: process_cycles(proc.pid) for key, (proc, _, _, _) in servers.items()}
        start = time.perf_counter()
        time.sleep(seconds)
        elapsed = time.perf_counter() - start
        for key, (proc, _, _, row) in servers.items():
            row["mcycles_s"] = (process_cycles(proc.pid) - cpu[key]) / elapsed / 1e6
        for key, (_, conn, _, row) in servers.items():
            assert set(names).issubset(json.loads(request(conn, "GET", "/info.json"))["resources"])
            rows[key].append(row)


def node_timers(source, count):
    script = f"""let n=0;setTick(()=>{{if(++n===550) console.log('done550')}});for(let i=0;i<{count};i++) setTimeout(()=>{{throw Error('early')}},120000);"""
    with subprocess.Popen(
        [os.environ["NODE_EXECUTABLE"], "-e", "require(" + json.dumps(str(Path(source).resolve())) + ")"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
    ) as p:
        try:

            def send(msg):
                p.stdin.write(json.dumps(msg).encode() + b"\n")
                p.stdin.flush()
                line = p.stdout.readline()
                if json.loads(line) == ["names"]:
                    return send(["GetResourceState"])
                assert json.loads(line)[0] == "ready", line[:100]
                return line

            send(["probe", [["test.js", script]], False, {}, None, False])
            for i in range(50):
                send(None)
            start = process_cycles(p.pid)
            begin = time.perf_counter()
            for i in range(500):
                line = send(None)
            assert b"done550" in line, line[:100]
            return {
                "mcycles": (process_cycles(p.pid) - start) / 1e6,
                "ms": (time.perf_counter() - begin) * 1000,
            }
        finally:
            p.stdin.close()
            try:
                p.wait(timeout=3)
            except subprocess.TimeoutExpired:
                p.kill()
                raise


def profile(binary, root, names, case):
    work = root / binary.stem
    work.mkdir(exist_ok=True)
    config = work / "server.toml"
    config.write_text(
        ("local_game=true\n" if case == "catalog" else "")
        + 'bind="127.0.0.1:0"\nresources_dir='
        + json.dumps(str(root / "resources"))
        + "\nstart_resources="
        + json.dumps(names)
    )
    result = subprocess.run(
        [binary, config],
        input=b"quit\n",
        cwd=work,
        env=dict(os.environ, FXSERVER_STARTUP_PROFILE="1"),
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        check=True,
        timeout=60,
    )
    line = next(line for line in result.stdout.splitlines() if b"Startup profile resources=" in line)
    timings = {key.decode(): float(value) for key, value in re.findall(rb"(\w+_ms)=([\d.]+)", line)}
    if timings["assets_ms" if case == "catalog" else "natives_ms"] <= 0:
        raise RuntimeError(f"No timed work for {case}")
    return timings


def lifecycle_fixture(root, case):
    count = 2 if case == "restart" else 128
    names = [f"probe{i:03}" for i in range(count)]
    for i, name in enumerate(names):
        folder = root / "resources" / name
        folder.mkdir(parents=True)
        (folder / "fxmanifest.lua").write_text(MANIFEST + "server_only 'yes'\nserver_script 'test.lua'\n")
        if case == "restart":
            script = (
                "print('CHILD_LOADED')"
                if i == 0
                else """
CreateThread(function()
    Wait(300)
    print('BATCH_BEGIN')
    for i = 1, 100 do
        assert(StopResource('probe000'))
        assert(StartResource('probe000'))
    end
    print('BATCH_DONE')
end)
"""
            )
        else:
            script = f"""
local workers = {8 if i < 104 else 7}
local resumes = 0
for i = 1, workers do
    CreateThread(function()
        while true do
            resumes = resumes + 1
            Wait(0)
        end
    end)
end
CreateThread(function()
    Wait(300)
    print('BATCH_BEGIN')
    local initial = resumes
    for i = 1, 200 do Wait(0) end
    assert(resumes - initial == workers * 200)
    print('BATCH_DONE')
end)
"""
        (folder / "test.lua").write_text(script)
    return names


def collect_lifecycle(proc, case):
    starts = loads = completed = 0
    required = 1 if case == "restart" else 128
    for line in proc.stdout:
        if b"BATCH_BEGIN" in line:
            if not starts:
                cpu = process_cycles(proc.pid)
                start = time.perf_counter()
            starts += 1
        elif starts and b"CHILD_LOADED" in line:
            loads += 1
        elif b"BATCH_DONE" in line:
            completed += 1
            if completed == required:
                assert starts == required and (case != "restart" or loads == 100)
                return {
                    "ms": (time.perf_counter() - start) * 1000,
                    "mcycles": (process_cycles(proc.pid) - cpu) / 1e6,
                    "peak_mib": peak_mib(proc),
                }
        elif b"Lua thread failed" in line or b"assertion failed" in line:
            raise RuntimeError(line)
    raise RuntimeError("Incomplete lifecycle workload")


def exec_aliases(binary, root, count):
    args = [binary]
    for i in range(count):
        args.extend(["+exec", "./" * i + "large.cfg"])
    args.extend(["+endpoint_add_tcp", "probe-end"])
    start = time.perf_counter()
    with subprocess.Popen(
        args, cwd=root, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
        creationflags=subprocess.CREATE_NO_WINDOW,
    ) as proc:
        try:
            output = proc.communicate(timeout=15)[0]
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.communicate()
            raise
        elapsed = (time.perf_counter() - start) * 1000
        limit = b"startup config byte limit exceeded" in output
        reached_validation = b'invalid TCP endpoint "probe-end"' in output
        assert proc.returncode != 0 and limit != reached_validation
        return dict(read_bytes=reads(proc), byte_limit=int(limit), elapsed_ms=elapsed)


def main():
    parser = argparse.ArgumentParser(description="Alternate Windows builds and check resource runtime paths")
    parser.add_argument("output", type=Path)
    parser.add_argument("binaries", type=Path, nargs=2)
    parser.add_argument("--batches", type=int, default=1, help="Transfer groups per packed server instance")
    parser.add_argument("--rounds", type=int, default=5)
    parser.add_argument(
        "--parallel-hosts",
        action="store_true",
        help="Sample both idle host processes in the same time window",
    )
    parser.add_argument("--seconds", type=float, default=3)
    parser.add_argument(
        "--managed",
        type=Path,
        help="Directory with compiled Host.exe, CitizenFX.Core.Server.dll and Starter.net.dll",
    )
    parser.add_argument("--node-sources", type=Path, nargs=2, help="Paths to the matching node.js files")
    cases = [
        "config",
        "pack",
        "hosts0",
        "hosts8",
        "hosts32",
        "idle8",
        "managed8",
        "profile128",
        "catalog",
        "node0",
        "node1000",
        "node10000",
        "largeconfig",
        "restart",
        "distributed",
        "dynamic512",
        "warmpack",
        "aliases0",
        "aliases1",
        "aliases8",
        "aliases9",
    ]
    parser.add_argument("--cases", nargs="+", choices=cases, default=cases[:4] + cases[7:9])
    args = parser.parse_args()
    bins = [b.resolve(strict=True) for b in args.binaries]
    if (
        not __debug__
        or bins[0].stem == bins[1].stem
        or args.rounds < 1
        or args.batches < 1
        or not 0 < args.seconds < 100
    ):
        parser.error("Use distinct names and positive rounds with Python assertions enabled")
    results = {}
    for case in args.cases:
        rows = results[case] = {b.stem: [] for b in bins}
        host_case = case.startswith(("hosts", "idle", "managed"))
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            if case == "warmpack":
                results[case] = warm_pack(bins, root, args.rounds)
                args.output.write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")
                continue
            if case.startswith("aliases"):
                (root / "large.cfg").write_bytes(b"ensure from_file\n#".ljust(950 * 1024, b"a"))
            elif case in ("config", "pack"):
                names, hashes = fixture(root, case)
            elif case == "largeconfig":
                names = ["probe000"]
                hashes = streams(root, 4096, 4)
            elif case == "profile128":
                names, _ = startup(root, 128, 128)
            elif case in ("restart", "distributed"):
                names = lifecycle_fixture(root, case)
            elif case == "dynamic512":
                names, options = startup(root, 512)
                for path in (root / "resources").glob("*/fxmanifest.lua"):
                    with path.open("a") as manifest:
                        manifest.write("local label = 'dynamic'\ndescription(label)\n")
            elif case == "catalog":
                names = ["probe000"]
                streams(root, 4096, 4)
                for binary in bins:
                    profile(binary, root, names, case)
            elif host_case:
                managed = None
                if case == "managed8":
                    if not args.managed:
                        parser.error("Pass --managed for the C# host trials")
                    managed = args.managed.resolve(strict=True)
                count = int(re.search(r"\d+", case).group())
                names, toml = host_fixture(root, count, managed, not case.startswith("idle"))
            for i in range(args.rounds):
                if host_case:
                    order = bins if i % 2 == 0 else bins[::-1]
                    for group in [order] if args.parallel_hosts else [[binary] for binary in order]:
                        measure_hosts(group, root, names, toml, args.seconds, rows)
                    continue
                for binary in bins if i % 2 == 0 else bins[::-1]:
                    if case.startswith("aliases"):
                        row = exec_aliases(binary, root, int(case.removeprefix("aliases")))
                    elif case in ("config", "pack", "largeconfig"):
                        row = assets(binary, root, names, hashes, case, args.batches)
                    elif case == "dynamic512":
                        with running(binary, root, names, case, workdir=root, **options) as (_, _, _, row):
                            pass
                    elif case in ("restart", "distributed"):
                        with running(binary, root, names, case) as (proc, _, pool, _):
                            row = pool.submit(collect_lifecycle, proc, case).result(timeout=30)
                    elif case.startswith("node"):
                        if not args.node_sources:
                            parser.error("Pass --node-sources for the Node timer trials")
                        row = node_timers(args.node_sources[bins.index(binary)], int(case[4:]))
                    else:
                        row = profile(binary, root, names, case)
                    rows[binary.stem].append(row)
            for name, data in rows.items():
                print(
                    case,
                    name,
                    {k: round(statistics.median(r[k] for r in data), 3) for k in data[0]},
                    flush=True,
                )
            args.output.write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
