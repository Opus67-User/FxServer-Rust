import argparse
import ctypes
import hashlib
import http.client
import json
import random
import statistics
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack, contextmanager, nullcontext
from pathlib import Path

import startup_stream_benchmark
import timer_benchmark
from server_benchmark import PROBES
from startup_stream_benchmark import listening, request
from timer_benchmark import process_cycles


CASES = ("empty", "idle", "registry", "events", "cancel", "glob", "shared_glob", "source", "config", "archive", "pack")
PATTERNS = {"glob": "tree/**/*.lua", "shared_glob": "tree/**/*", "source": "tree/*.lua"}
MANIFEST = "fx_version 'cerulean'\ngame 'gta5'\n"
SCRIPTS = {
    "registry": """
local n=0
local start=GetGameTimer()
for i=1,2000 do n=n+GetNumResources() end
assert(n==1024000)
print('SAMPLE='..(GetGameTimer()-start))
""",
    "events": """
local hits=0
AddEventHandler('audit',function() hits=hits+1 end)
local start=GetGameTimer()
for i=1,1000 do TriggerEvent('audit') end
assert(hits==1000)
print('SAMPLE='..(GetGameTimer()-start))
""",
    "cancel": """
local ids={}
local fired=0
for i=1,4096 do
    ids[i]=CreateThread(function() Wait(0) fired=fired+1 end)
end
Wait(0)
local start=GetGameTimer()
for i=0,4095 do assert(ClearTimeout(ids[(i*1999)%4096+1])) end
print('SAMPLE='..(GetGameTimer()-start))
Wait(0)
assert(fired==0)
"""
}


REGISTRY_PROBES = {
    "registry_metadata_count": ("GetNumResourceMetadata(resource, 'description')", 1),
    "registry_metadata": ("#GetResourceMetadata(resource, 'description', 0)", len("Benchmark")),
    "registry_path": ("#GetResourcePath(resource):match('[^/\\\\]+$')", len("probe000")),
    "registry_game": ("#GetGameName()", len("fxserver")),
    "registry_count": ("(GetNumResources() > 0 and 1 or 0)", 1),
    "registry_index": ("(GetResourceByFindIndex(-1) == nil and 1 or 0)", 1),
}
REGISTRY_PROBES["registry_combined"] = (
    PROBES["registry"].operation, sum(expected for _, expected in REGISTRY_PROBES.values())
)
REGISTRY_PROBES["registry_path_equal"] = ("(GetResourcePath(resource) == path and 1 or 0)", 1)
REGISTRY_PROBES["registry_cached_path"] = ("#path:match('[^/\\\\]+$')", len("probe000"))


def registry_script(case):
    operation, expected = REGISTRY_PROBES[case]
    iterations = PROBES["registry"].iterations if case == "registry_combined" else 25000
    return f"""
local resource = GetCurrentResourceName()
local path = GetResourcePath(resource)
local sum = 0
local start = GetGameTimer()
for i = 1, {iterations} do
    sum = (sum + {operation}) % 2147483647
end
local elapsed = GetGameTimer() - start
assert(sum == {iterations * expected}, sum)
print('SAMPLE=' .. elapsed)
"""


SCRIPTS.update({case: registry_script(case) for case in REGISTRY_PROBES})


def fixture(root, case):
    count = {"empty": 128, "idle": 128, "registry": 512, "events": 16}.get(case, 1)
    names = [f"probe{i:03}" for i in range(count)]
    for name in names:
        folder = root / "resources" / name
        folder.mkdir(parents=True)
        manifest = MANIFEST
        if case == "idle":
            manifest += "server_only 'yes'\nserver_script 'idle.lua'\n"
            (folder / "idle.lua").write_text("assert(GetCurrentResourceName())")
        if case == "events" and name != names[0]:
            manifest += "server_script 'event.lua'\n"
            (folder / "event.lua").write_text("AddEventHandler('audit',function() end)")
        (folder / "fxmanifest.lua").write_text(manifest)
    probe = root / "resources" / names[0]
    extra = ""
    if case in SCRIPTS:
        extra = "server_script 'run.lua'\n"
        if case in REGISTRY_PROBES:
            extra += "description 'Benchmark'\n"
        (probe / "run.lua").write_text("CreateThread(function() Wait(100)\nfor batch=1,8 do\n"
                                      + SCRIPTS[case] + "\nWait(0) end print('AUDIT_OK') end)")
    if case in PATTERNS:
        pattern = PATTERNS[case]
        extra = f"server_only 'yes'\nserver_script '{pattern}'\nserver_script 'verify.lua'\n"
        for i in range(128):
            name = f"g{i//8}/d{i}/a.lua" if case != "source" else f"{i:03}.lua"
            path = probe / "tree" / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("total=(total or 0)+1\n" + (" " * 65536 if case == "source" else ""))
        (probe / "verify.lua").write_text("assert(total==128) print('RESEARCH_SCRIPT_OK')")
    hashes = {}
    if case in ("config", "pack", "archive"):
        directory = probe / ("ui" if case == "archive" else "stream")
        directory.mkdir()
        if case == "archive":
            extra = "files {'ui/*.bin'}\n"
        sizes = {"config": [4096] * 1024, "archive": [1048576] * 48,
                 "pack": [16 * 1048576] * 4 + [16384] * 60}[case]
        for i, size in enumerate(sizes):
            path = directory / (f"a{i:04}.bin" if case == "archive" else f"a{i:04}.ytd")
            data = bytes([i % 251]) * size
            path.write_bytes(data)
            hashes[path.name] = hashlib.sha1(data).hexdigest()
    if extra:
        (probe / "fxmanifest.lua").write_text(MANIFEST + extra)
    return names[:1] if case == "registry" else names, hashes


def peak_mib(process):
    if sys.platform == "linux":
        for line in Path(f"/proc/{process.pid}/status").read_text(encoding="ascii", errors="replace").splitlines():
            if line.startswith("VmHWM:"):
                return int(line.split()[1]) / 1024
        raise RuntimeError("Missing peak resident memory in /proc status")
    counters = (ctypes.c_size_t * 12)()
    if not ctypes.windll.psapi.GetProcessMemoryInfo(
            ctypes.c_void_p(int(process._handle)), ctypes.byref(counters), ctypes.sizeof(counters)):
        raise ctypes.WinError()
    return counters[1] / 1048576


@contextmanager
def running(binary, root, names, case, *, workdir=None, exec_cfg=None, discovered=None, toml=None,
            startup_lines=None):
    directory = tempfile.TemporaryDirectory() if workdir is None else nullcontext(workdir)
    with directory as work, ThreadPoolExecutor(1) as pool:
        config = Path(work) / "server.toml"
        args = [binary, config]
        if exec_cfg:
            args.extend(["+exec", exec_cfg])
        if toml is None:
            toml = ('bind="127.0.0.1:0"\nlocal_game=true\nresources_dir='
                    + json.dumps(str(root / "resources")) + '\nstart_resources=' + json.dumps([] if exec_cfg else names))
        config.write_text(toml)
        start = time.perf_counter()
        proc = subprocess.Popen(args, cwd=work, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                stderr=subprocess.STDOUT, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
        connection = None
        try:
            port, count = pool.submit(listening, proc, case in PATTERNS, startup_lines).result(timeout=60)
            if discovered is None:
                discovered = 512 if case == "registry" else len(names)
            assert count == discovered, (count, discovered)
            connection = http.client.HTTPConnection("127.0.0.1", port, timeout=15)
            info = json.loads(request(connection, "GET", "/info.json"))
            ready = (time.perf_counter() - start) * 1000
            if case == "freeroam":
                assert set(info["resources"]) == set(names) | {"hardcap"}
            else:
                assert set(names) == {n for n in info["resources"] if n.startswith("probe")}
            row = {"ready_ms": ready}
            if sys.platform == "win32":
                row["ready_mcycles"] = process_cycles(proc.pid) / 1e6
            row["peak_mib"] = peak_mib(proc)
            yield proc, connection, pool, row
        finally:
            if connection:
                connection.close()
            if proc.poll() is None:
                proc.stdin.write(b"quit\n")
                proc.stdin.flush()
                try:
                    proc.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()
            proc.stdin.close()
            proc.stdout.close()


def samples(proc):
    rows = []
    for line in proc.stdout:
        if b"SAMPLE=" in line:
            rows.append(int(line.split(b"SAMPLE=")[-1]))
        if b"AUDIT_OK" in line:
            assert len(rows) == 8
            return statistics.median(rows[1:])
        if b"error" in line.lower():
            raise RuntimeError(line)
    raise RuntimeError("Incomplete samples")


def parallel_download(port, headers, hashes):
    names = sorted(hashes)[:4]

    def fetch(name):
        conn = http.client.HTTPConnection("127.0.0.1", port, timeout=15)
        try:
            return request(conn, "GET", "/files/probe000/" + name, headers=headers)
        finally:
            conn.close()

    with ThreadPoolExecutor(4) as pool:
        start = time.perf_counter()
        bodies = list(pool.map(fetch, names))
        elapsed = (time.perf_counter() - start) * 1000
    for name, body in zip(names, bodies):
        assert len(body) == 16 * 1024 * 1024 and hashlib.sha1(body).hexdigest() == hashes[name]
    return elapsed


def measure(binary, root, names, hashes, case):
    with running(binary, root, names, case) as (proc, conn, pool, row):
        if case in SCRIPTS:
            row["batch_ms"] = pool.submit(samples, proc).result(timeout=20)
        elif case == "idle":
            time.sleep(.2)
            start = time.perf_counter()
            initial = process_cycles(proc.pid)
            time.sleep(1.5)
            row["mcycles_s"] = (process_cycles(proc.pid) - initial) / (time.perf_counter() - start) / 1e6
        elif hashes:
            response = request(conn, "POST", "/client", "method=initConnect&name=Perf&guid=42&protocol=12&gameName=gta5")
            headers = {"X-CitizenFX-Token": json.loads(response)["token"]}
            timings = []
            for _ in range(15 if case == "config" else 1):
                start = time.perf_counter()
                raw = request(conn, "POST", "/client", "method=getConfiguration&resources=probe000", headers)
                timings.append((time.perf_counter() - start) * 1000)
                resource = json.loads(raw)["resources"][0]
                if not raw.endswith(b"\r\n"):
                    raise RuntimeError("Missing configuration line ending")
                if case != "archive":
                    assert {k: v["hash"] for k, v in resource["streamFiles"].items()} == hashes
            row["package_digest"] = hashlib.sha256(json.dumps(resource).encode()).hexdigest()
            if case == "config":
                row["config_ms"] = statistics.median(timings[3:])
            else:
                files = hashes if case == "pack" else resource["files"]
                for name, digest in files.items():
                    body = request(conn, "GET", "/files/probe000/" + name, headers=headers)
                    assert hashlib.sha1(body).hexdigest() == digest
                if case == "archive":
                    row["sha1"] = files["resource.rpf"]
                if case == "pack":
                    row["parallel_ms"] = parallel_download(conn.port, headers, hashes)
        return row


def sustained(binaries, output):
    results = {}
    for case in ("one_stream", "many_streams"):
        samples = results[case] = {p.stem: [] for p in binaries}
        for order in (binaries, binaries[::-1]):
            with tempfile.TemporaryDirectory() as directory, ExitStack() as stack:
                root = Path(directory)
                _, names, hashes = startup_stream_benchmark.fixture(root, case)
                servers = {}
                for binary in order:
                    proc, conn, _, _ = stack.enter_context(running(binary, root, list(names), case))
                    reply = request(conn, "POST", "/client", "method=initConnect&name=Perf&guid=42&protocol=12&gameName=gta5")
                    headers = {"X-CitizenFX-Token": json.loads(reply)["token"]}
                    servers[binary] = proc, conn, headers
                for i in range(21):
                    for binary in order if i % 2 == 0 else order[::-1]:
                        proc, conn, headers = servers[binary]
                        start_cycles = process_cycles(proc.pid)
                        elapsed = 0
                        for name, digest in hashes.items():
                            start = time.perf_counter()
                            body = request(conn, "GET", "/files/probe000/" + name, headers=headers)
                            elapsed += time.perf_counter() - start
                            assert hashlib.sha1(body).hexdigest() == digest
                        cycles = process_cycles(proc.pid) - start_cycles
                        if i:
                            samples[binary.stem].append({"download_ms": elapsed * 1000, "mcycles": cycles / 1e6})
        for name, rows in samples.items():
            print(case, name, {k: statistics.median(r[k] for r in rows) for k in rows[0]}, flush=True)
        output.write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")


def downloads(binaries, output):
    results = {}
    with tempfile.TemporaryDirectory() as directory:
        for case in ("one_stream", "many_streams"):
            samples = results[case] = {p.stem: [] for p in binaries}
            for builder in binaries:
                root = Path(directory) / builder.stem / case
                prepared = startup_stream_benchmark.fixture(root, case)
                startup_stream_benchmark.measure(builder, case, prepared)
                for i in range(16):
                    for binary in binaries if i % 2 == 0 else binaries[::-1]:
                        row = startup_stream_benchmark.measure(binary, case, prepared)
                        samples[binary.stem].append(row)
            for name, rows in samples.items():
                print(case, name, statistics.median(row["download_ms"] for row in rows), flush=True)
            output.write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")


def controls(binaries, output):
    if len(binaries) != 2:
        raise ValueError("The control suites require two executables")
    output.mkdir(parents=True, exist_ok=True)
    builds = list(zip(("base", "new"), binaries))
    timers = {label: [] for label, _ in builds}
    for i in range(32):
        for label, binary in builds if i % 2 == 0 else builds[::-1]:
            timers[label].append(timer_benchmark.measure(binary, 10000, "cancel"))
    (output / "timer-repeat.json").write_text(json.dumps(timers, indent=2) + "\n", encoding="utf-8")
    samples = {}
    with tempfile.TemporaryDirectory() as directory:
        prepared = {
            (p, case): startup_stream_benchmark.fixture(Path(directory) / p.stem / case, case)
            for p in binaries for case in startup_stream_benchmark.CASES
        }
        rng = random.Random(38781)
        for i in range(10):
            order = list(startup_stream_benchmark.CASES)
            rng.shuffle(order)
            for case in order:
                pair = samples.setdefault(case, {p.stem: [] for p in binaries})
                for binary in binaries if i % 2 == 0 else binaries[::-1]:
                    result = startup_stream_benchmark.measure(binary, case, prepared[binary, case])
                    pair[binary.stem].append(result)
    (output / "startup-paired.json").write_text(json.dumps(samples, indent=2) + "\n", encoding="utf-8")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("output", type=Path)
    parser.add_argument("binaries", type=Path, nargs="+")
    parser.add_argument("--rounds", type=int, default=7)
    parser.add_argument("--cases", nargs="+", choices=(*CASES, *REGISTRY_PROBES), default=CASES)
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--controls", action="store_true", help="Repeat timer and startup controls in an output directory")
    group.add_argument("--downloads", action="store_true", help="Compare warm downloads using the same packs")
    group.add_argument("--sustained", action="store_true", help="Compare repeated downloads on live processes")
    args = parser.parse_args()
    binaries = [p.resolve(strict=True) for p in args.binaries]
    if len(set(p.stem for p in binaries)) != len(binaries) or args.rounds < 1:
        parser.error("Use distinct executable names and at least one measured round")
    if not __debug__:
        parser.error("Run without -O so validation remains enabled")
    if args.controls:
        controls(binaries, args.output)
        return
    if args.downloads:
        downloads(binaries, args.output)
        return
    if args.sustained:
        sustained(binaries, args.output)
        return
    data = {}
    with tempfile.TemporaryDirectory() as directory:
        for index, case in enumerate(args.cases):
            root = Path(directory) / (f"registry{index:03d}" if case in REGISTRY_PROBES else case)
            names, hashes = fixture(root, case)
            rows = data[case] = {p.stem: [] for p in binaries}
            for i in range(args.rounds + 1):
                for binary in binaries if i % 2 else binaries[::-1]:
                    result = measure(binary, root, names, hashes, case)
                    if i:
                        rows[binary.stem].append(result)
            if hashes:
                assert len({r["package_digest"] for trials in rows.values() for r in trials}) == 1
            args.output.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
            for name, trials in rows.items():
                print(case, name, {k: round(statistics.median(r[k] for r in trials), 3)
                                   for k, v in trials[0].items() if isinstance(v, (int, float))}, flush=True)


if __name__ == "__main__":
    main()
