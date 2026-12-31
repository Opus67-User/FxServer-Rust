"""Measure the same loopback HTTP and Lua workloads on two Windows server builds."""

import argparse
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
from dataclasses import dataclass, replace
import errno
import http.client
import json
import os
from pathlib import Path
import re
import select
import socket
import statistics
import subprocess
import tempfile
import threading
import time


REPO = Path(__file__).resolve().parents[2]
PATH = "/dynamic.json"
HTTP_ROUNDS = 7
LUA_ROUNDS = 9
OPERATIONS = 25_000
VARIABLE = "fxserver_rust_bench"
MARKER = re.compile(r"\[server-bench\] ([a-z]+_\d+) (begin|end)(?: (-?\d+))?")


@dataclass(frozen=True)
class LuaWorkload:
    operation: str
    iterations: int = OPERATIONS
    setup: str = ""
    finish: str = ""


PLAYER = (
    "local player = {name = 'Player', job = 'police', cash = 5000, coords = vector3(1.0, 2.0, 3.0), items = {}}\n"
    "for i = 1, 20 do player.items[i] = {name = 'item_' .. i, count = i, weight = i * 10} end\n"
)


PROBES = {
    "arithmetic": LuaWorkload("i * 31"),
    "hash": LuaWorkload("GetHashKey(models[(i % 2) + 1])"),
    "convar": LuaWorkload(f"GetConvarInt('{VARIABLE}', 0)"),
    "state": LuaWorkload("(GetResourceState(resource) == 'starting' and 1 or 0)"),
    "simulation": LuaWorkload(
        "math.floor(math.sqrt((i % 257)^2 + (i % 73)^2) * 16) + ((i * 48271) ~ (i >> 2))"
    ),
    "named": LuaWorkload(
        "GetHashKey(models[(i % 2) + 1]) + GetConvarInt(variable, 0) + #GetConvar(variable, '')"
        " + math.floor(GetConvarFloat('bench_decimal', 0) * 8) + GetConvarBool('bench_flag', true)"
        " + (GetResourceState(resource) == 'starting' and 1 or 0)"
        " + #GetCurrentResourceName() + IsDuplicityVersion()",
        iterations=500,
        setup=f"local variable = '{VARIABLE}'\n",
    ),
    "hashed": LuaWorkload(
        "invoke(0x98EFF6F1, models[(i % 2) + 1], integer) + invoke(0x935C0AB2, variable, 0, integer)"
        " + #invoke(0x6CCD2564, variable, '', string_result)"
        " + math.floor(invoke(0x009E666D, 'bench_decimal', 0, float) * 8)"
        " + invoke(0x7E8EBFE5, 'bench_flag', true, integer)"
        " + (invoke(0x4039B485, resource, string_result) == 'starting' and 1 or 0)"
        " + #invoke(0xE5E9EBBB, string_result) + invoke(0xCF24C52E, integer)",
        iterations=500,
        setup=(
            f"local variable = '{VARIABLE}'\n"
            "local invoke = Citizen.InvokeNative\n"
            "local integer = Citizen.ResultAsInteger()\n"
            "local float = Citizen.ResultAsFloat()\n"
            "local string_result = Citizen.ResultAsString()\n"
        ),
    ),
    "registry": LuaWorkload(
        "GetNumResourceMetadata(resource, 'description') + #GetResourceMetadata(resource, 'description', 0)"
        " + #GetResourcePath(resource):match('[^/\\\\]+$') + #GetGameName()"
        " + (GetNumResources() > 0 and 1 or 0) + (GetResourceByFindIndex(-1) == nil and 1 or 0)",
        iterations=5_000,
    ),
    "kvp": LuaWorkload(
        "GetResourceKvpInt('number') + math.floor(GetResourceKvpFloat('decimal') * 8)"
        " + #GetResourceKvpString('label')",
        iterations=5_000,
        setup=(
            "SetResourceKvpIntNoSync('number', 17)\n"
            "SetResourceKvpFloatNoSync('decimal', 1.25)\n"
            "SetResourceKvpNoSync('label', 'parity')\n"
        ),
    ),
    "kvpmutation": LuaWorkload(
        "mutate(i)",
        iterations=2_000,
        setup=(
            "local keys = {}\n"
            "for i = 1, 32 do keys[i] = 'entry_' .. i end\n"
            "local function mutate(i)\n"
            "    local key = keys[(i % #keys) + 1]\n"
            "    SetResourceKvpIntNoSync(key, i)\n"
            "    local value = GetResourceKvpInt(key)\n"
            "    DeleteResourceKvpNoSync(key)\n"
            "    assert(GetResourceKvpInt(key) == 0)\n"
            "    return value\n"
            "end\n"
        ),
    ),
    "kvpscan": LuaWorkload(
        "scan()",
        iterations=300,
        setup=(
            "for i = 1, 32 do SetResourceKvpIntNoSync(('scan_%02d'):format(i), i) end\n"
            "local function scan()\n"
            "    local handle = StartFindKvp('scan_')\n"
            "    assert(handle >= 0)\n"
            "    local count, sum = 0, 0\n"
            "    while true do\n"
            "        local key = FindKvp(handle)\n"
            "        if key == nil then break end\n"
            "        count = count + 1\n"
            "        sum = sum * 31 + string.byte(key, -1)\n"
            "    end\n"
            "    EndFindKvp(handle)\n"
            "    assert(count == 32)\n"
            "    return sum % 2147483647\n"
            "end\n"
        ),
    ),
    "files": LuaWorkload(
        "#LoadResourceFile(resource, 'payload.bin') + #invoke(0x76A9EE1F, resource, 'payload.bin', string_result)",
        iterations=1_000,
        setup=(
            "local invoke = Citizen.InvokeNative\n"
            "local string_result = Citizen.ResultAsString()\n"
            "local payload = 'bench\\0bytes'\n"
            "assert(SaveResourceFile(resource, 'payload.bin', payload, #payload) == 1)\n"
            "assert(LoadResourceFile(resource, 'payload.bin') == payload)\n"
            "assert(invoke(0x76A9EE1F, resource, 'payload.bin', string_result) == payload)\n"
        ),
    ),
    "event": LuaWorkload(
        "(TriggerEvent(event, player) and received)",
        iterations=1_000,
        setup=PLAYER + (
            "local received, event = 0, 'bench:' .. resource\n"
            "AddEventHandler(event, function(data) received = #data.items end)\n"
        ),
    ),
    "clientevent": LuaWorkload("send()", iterations=1_000, setup=PLAYER + (
        "local function send() TriggerClientEvent('bench:event', -1, player) return 1 end\n"
    )),
    "statebag": LuaWorkload(
        "#GlobalState[resource].items", iterations=1_000, setup=PLAYER + "GlobalState[resource] = player\n",
    ),
    "jsonencode": LuaWorkload("#json.encode(player)", iterations=1_000, setup=PLAYER),
    "jsondecode": LuaWorkload(
        "#json.decode(text).items", iterations=1_000, setup=PLAYER + "local text = json.encode(player)\n",
    ),
    "msgpackpack": LuaWorkload("#msgpack.pack(player)", iterations=1_000, setup=PLAYER),
    "msgpackunpack": LuaWorkload(
        "#msgpack.unpack(packed).items", iterations=1_000, setup=PLAYER + "local packed = msgpack.pack(player)\n",
    ),
    "password": LuaWorkload(
        "(VerifyPasswordHash('synthetic-password', digest) or 0)",
        iterations=3,
        setup="local digest = '$2a$11$......................Pv9IKrBd2dA7nt87xgafYHXlrDYFD9C'\n",
    ),
}


def free_port():
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        return listener.getsockname()[1]


def write_fixtures(root, probes):
    names = []
    for index in range(LUA_ROUNDS + 1):
        for label, workload in probes.items():
            name = f"{label}_{index:02}"
            folder = root / "resources" / name
            folder.mkdir(parents=True)
            (folder / "fxmanifest.lua").write_text(
                "fx_version 'cerulean'\ngame 'gta5'\ndescription 'Benchmark'\nserver_script 'server.lua'\n",
                encoding="utf-8",
            )
            (folder / "server.lua").write_text(
                "local models = {'adder', 'sultan'}\n"
                "local resource = GetCurrentResourceName()\n"
                "local sum = 0\n"
                f"{workload.setup}"
                f"print('[server-bench] {name} begin')\n"
                f"for i = 1, {workload.iterations} do\n"
                f"    sum = (sum + {workload.operation}) % 2147483647\n"
                "end\n"
                f"{workload.finish}"
                f"print(('[server-bench] {name} end %d'):format(sum))\n",
                encoding="utf-8",
            )
            names.append(name)
    return names


class Server:
    def __init__(self, command, root, names, port, key):
        self.port = port
        self.names = names
        self.key = key
        self.events = {}
        self.lines = []
        self.changed = threading.Condition()
        self.process = subprocess.Popen(
            command,
            cwd=root,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            encoding="utf-8",
            errors="replace",
            env={k: v for k, v in os.environ.items() if k != "CFX_BENCH_LICENSE_KEY"},
            creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
        )
        self.reader = threading.Thread(target=self.read_output, daemon=True)
        self.reader.start()

    def read_output(self):
        for line in self.process.stdout:
            stamp = time.perf_counter_ns()
            marker = MARKER.search(line)
            with self.changed:
                if marker:
                    name, event, checksum = marker.groups()
                    self.events[name, event] = stamp, checksum
                self.lines.append(line.replace(self.key, "[redacted]") if self.key else line)
                if len(self.lines) > 40:
                    del self.lines[0]
                self.changed.notify_all()

    def ready(self):
        deadline = time.monotonic() + 90
        endpoint_keys = ("hostname", "gametype", "mapname", "clients", "sv_maxclients")
        while time.monotonic() < deadline:
            with self.changed:
                if self.process.poll() is not None:
                    break
                ready = all((name, "end") in self.events for name in self.names)
                if not ready:
                    self.changed.wait(timeout=0.15)
            if ready:
                try:
                    with_http = http.client.HTTPConnection("127.0.0.1", self.port, timeout=1)
                    try:
                        with_http.request("GET", PATH)
                        response = with_http.getresponse()
                        body = response.read()
                        if response.status == 200:
                            data = json.loads(body)
                            observed = tuple(str(data[key]) for key in endpoint_keys)
                            if observed != ("Parity benchmark", "Freeroam", "San Andreas", "0", "8"):
                                raise RuntimeError(f"Unexpected endpoint state: {observed}")
                            return len(body)
                    finally:
                        with_http.close()
                except (OSError, http.client.HTTPException):
                    time.sleep(0.1)
        raise RuntimeError("Server did not reach the benchmark state:\n" + "".join(self.lines))

    def lua_samples(self, label):
        samples = []
        for index in range(1, LUA_ROUNDS + 1):
            name = f"{label}_{index:02}"
            start, _ = self.events[name, "begin"]
            end, checksum = self.events[name, "end"]
            samples.append(((end - start) / 1e6, int(checksum)))
        return samples

    def close(self):
        try:
            if self.process.poll() is None:
                self.process.terminate()
                try:
                    self.process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    self.process.kill()
                    self.process.wait()
        finally:
            self.process.stdin.close()
            self.reader.join(timeout=5)
            self.process.stdout.close()


def launch(stack, binary, root, names, key, stock):
    port = free_port()
    if stock:
        config = root / "benchmark.cfg"
        config.write_text(
            f'set sv_licenseKey "{key}"\nsv_lan true\nsv_master1 ""\n'
            f'endpoint_add_tcp "127.0.0.1:{port}"\n'
            f'endpoint_add_udp "127.0.0.1:{port}"\n'
            'sv_hostname "Parity benchmark"\nset gametype "Freeroam"\nset mapname "San Andreas"\n'
            'sv_maxclients 8\nsv_registerMulticastDns false\n'
            + f'set {VARIABLE} "24units"\n'
            + 'set bench_decimal "1.25"\n'
            + "".join(f"ensure {name}\n" for name in names),
            encoding="utf-8",
        )
        command = [str(binary), "+exec", config.name]
    else:
        config = root / "benchmark.toml"
        config.write_text(
            f'bind = "127.0.0.1:{port}"\nhostname = "Parity benchmark"\n'
            'gametype = "Freeroam"\nmapname = "San Andreas"\n'
            'max_clients = 8\nlocal_game = true\nlocal_voice = true\n'
            f"start_resources = {json.dumps(names)}\n"
            f'[convars]\n{VARIABLE} = "24units"\nbench_decimal = "1.25"\n',
            encoding="utf-8",
        )
        command = [str(binary), config.name]

    stack.callback(config.unlink, missing_ok=True)
    server = Server(command, root, names, port, key)
    stack.callback(server.close)
    body_bytes = server.ready()
    try:
        config.unlink()
    except PermissionError:
        pass
    return server, body_bytes


def connect_loopback(address, timeout, source_address):
    sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    try:
        if source_address:
            sock.bind(source_address)
        sock.setblocking(False)
        error = sock.connect_ex(address)
        sock.settimeout(timeout)
        if error in (errno.EINPROGRESS, errno.EWOULDBLOCK, errno.EALREADY):
            _, writable, failed = select.select([], [sock], [sock], timeout)
            if not writable and not failed:
                raise TimeoutError("Loopback TCP connection timed out")
            error = sock.getsockopt(socket.SOL_SOCKET, socket.SO_ERROR)
        if error:
            raise OSError(error, f"Loopback TCP connect failed ({errno.errorcode.get(error, error)})")
        return sock
    except BaseException:
        sock.close()
        raise


def loopback_http(port, timeout, legacy=False):
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=timeout)
    if os.name == "nt" and not legacy:
        connection._create_connection = connect_loopback
    return connection


def http_trial(port, workers, per_worker, close_connections):
    barrier = threading.Barrier(workers + 1)

    def worker():
        connection = loopback_http(port, timeout=5)
        latencies = []
        closed = 0
        headers = {"Connection": "close"} if close_connections else {}
        try:
            barrier.wait()
            for _ in range(per_worker):
                start = time.perf_counter_ns()
                connection.request("GET", PATH, headers=headers)
                response = connection.getresponse()
                body = response.read()
                end = time.perf_counter_ns()
                if response.status != 200 or not body.startswith(b"{"):
                    raise RuntimeError(f"{PATH} returned HTTP {response.status} or an invalid body")
                closed += response.will_close
                if close_connections:
                    connection.close()
                latencies.append((end - start) / 1e6)
        finally:
            connection.close()
        return latencies, closed

    with ThreadPoolExecutor(max_workers=workers) as pool:
        jobs = [pool.submit(worker) for _ in range(workers)]
        start = time.perf_counter_ns()
        barrier.wait()
        results = [job.result() for job in jobs]
        elapsed = (time.perf_counter_ns() - start) / 1e9

    latencies = sorted(sample for samples, _ in results for sample in samples)
    p95_index = (95 * len(latencies) + 99) // 100 - 1
    return {
        "requests": len(latencies),
        "connections_closed": sum(closed for _, closed in results),
        "req_per_sec": len(latencies) / elapsed,
        "p50_ms": statistics.median(latencies),
        "p95_ms": latencies[p95_index],
    }


def run_http(servers, order):
    measured = {}
    for mode, request_close in (("keep_alive", False), ("new_tcp", True)):
        for workers, per_worker in ((1, 192), (8, 40), (32, 16)):
            rounds = {name: [] for name in servers}
            for server in servers.values():
                http_trial(server.port, workers, min(per_worker, 8), request_close)
            for index in range(HTTP_ROUNDS):
                trial_order = order if index % 2 == 0 else order[::-1]
                for name in trial_order:
                    result = http_trial(servers[name].port, workers, per_worker, request_close)
                    rounds[name].append(result)
            measured[f"{mode}/{workers}"] = rounds
            print(f"Measured {mode} with {workers} connections", flush=True)
    return measured


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--stock", type=Path, required=True, help="original FXServer.exe")
    parser.add_argument("--rust", type=Path, default=REPO / "target/release/fxserver-rust.exe")
    parser.add_argument("--output", type=Path, required=True, help="write raw measurements as JSON")
    parser.add_argument("--reverse-order", action="store_true", help="start Rust before stock")
    suites = parser.add_mutually_exclusive_group()
    suites.add_argument("--dispatch-only", action="store_true", help="compare implicit and explicit integer results")
    suites.add_argument("--kvp-flush", action="store_true", help="time KVP mutations including a final flush")
    suites.add_argument("--kvp-misses", action="store_true", help="read distinct missing keys from a populated KVP store")
    args = parser.parse_args()
    key = os.environ.get("CFX_BENCH_LICENSE_KEY", "")
    if not re.fullmatch(r"cfxk_[A-Za-z0-9_-]+", key):
        parser.error("set CFX_BENCH_LICENSE_KEY to a valid FXServer registration key")
    if not args.stock.is_file() or not args.rust.is_file():
        parser.error("supply both server executables and build the Rust release first")

    with tempfile.TemporaryDirectory(prefix="fxserver-bench-") as scratch, ExitStack() as stack:
        root = Path(scratch)
        stock_root = root / "stock"
        rust_root = root / "rust"
        probes = PROBES
        focused = args.dispatch_only or args.kvp_flush or args.kvp_misses
        if args.dispatch_only:
            probes = {
                label: LuaWorkload(
                    f"invoke(0x935C0AB2, '{VARIABLE}', 0{suffix})",
                    iterations=2_000,
                    setup="local invoke=Citizen.InvokeNative\nlocal marker=Citizen.ResultAsInteger()\n",
                )
                for label, suffix in (("plain", ""), ("typed", ", marker"))
            }
        elif args.kvp_misses:
            probes = {
                "absent": LuaWorkload(
                    "GetResourceKvpInt(keys[i])",
                    iterations=2_000,
                    setup=(
                        "local keys = {}\n"
                        "for i = 1, 2000 do\n"
                        "    SetResourceKvpIntNoSync('kept_' .. i, i)\n"
                        "    keys[i] = 'missing_' .. i\n"
                        "end\n"
                        "FlushResourceKvp()\n"
                        "SetResourceKvpInt('ready', 1)\n"
                    ),
                )
            }
        elif args.kvp_flush:
            flush = "FlushResourceKvp()\n"
            probes = {
                "mutationflush": replace(PROBES["kvpmutation"], finish=flush),
                "retainedflush": LuaWorkload(
                    "write(i)",
                    iterations=2_000,
                    setup=(
                        "local keys = {}\n"
                        "for i = 1, 2000 do keys[i] = 'entry_' .. i end\n"
                        "local function write(i)\n"
                        "    SetResourceKvpIntNoSync(keys[i], i)\n"
                        "    return GetResourceKvpInt(keys[i])\n"
                        "end\n"
                    ),
                    finish=flush,
                ),
            }
        names = write_fixtures(stock_root, probes)
        write_fixtures(rust_root, probes)
        order = ("rust", "stock") if args.reverse_order else ("stock", "rust")
        inputs = {"stock": (args.stock.resolve(), stock_root), "rust": (args.rust.resolve(), rust_root)}
        servers = {}
        body_sizes = {}
        for name in order:
            binary, data = inputs[name]
            servers[name], body_sizes[name] = launch(stack, binary, data, names, key, name == "stock")
            print(f"{name}: Lua batches captured", flush=True)
        lua = {}
        for label in probes:
            stock_samples = servers["stock"].lua_samples(label)
            rust_samples = servers["rust"].lua_samples(label)
            checksums = {checksum for _, checksum in stock_samples + rust_samples}
            if (
                len(checksums) != 1
                or (args.dispatch_only and checksums != {48_000})
                or (args.kvp_flush and checksums != {2_001_000})
                or (args.kvp_misses and checksums != {0})
            ):
                raise RuntimeError(f"Unexpected Lua checksums for {label}: {sorted(checksums)}")
            lua[label] = {
                "stock": [elapsed for elapsed, _ in stock_samples],
                "rust": [elapsed for elapsed, _ in rust_samples],
                "checksum": stock_samples[0][1],
                "iterations_per_batch": probes[label].iterations,
            }

        result = {
            "http": {} if focused else run_http(servers, order),
            "http_body_bytes": body_sizes,
            "launch_order": order,
            "lua_ms": lua,
            "lua_operations_per_batch": 2_000 if focused else OPERATIONS,
        }

    args.output.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
