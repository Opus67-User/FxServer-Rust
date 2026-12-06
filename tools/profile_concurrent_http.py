import argparse
import ctypes
import http.client
import json
import statistics
import sys
import tempfile
import time
from contextlib import ExitStack
from ctypes import wintypes
from pathlib import Path

import server_benchmark as benchmark


STARTUP_PROBES = ("arithmetic", "hash", "convar", "state")
REQUESTS_PER_WORKER = {1: 192, 8: 40, 32: 16}
PROCESS_QUERY_LIMITED_INFORMATION = 0x1000


def process_cpu_sampler(process):
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    open_process = kernel.OpenProcess
    open_process.argtypes = (wintypes.DWORD, wintypes.BOOL, wintypes.DWORD)
    open_process.restype = wintypes.HANDLE
    close_handle = kernel.CloseHandle
    close_handle.argtypes = (wintypes.HANDLE,)
    close_handle.restype = wintypes.BOOL
    get_times = kernel.GetProcessTimes
    filetime_pointer = ctypes.POINTER(wintypes.FILETIME)
    get_times.argtypes = (wintypes.HANDLE,) + (filetime_pointer,) * 4
    get_times.restype = wintypes.BOOL

    def sample():
        handle = open_process(PROCESS_QUERY_LIMITED_INFORMATION, False, process.pid)
        if not handle:
            raise ctypes.WinError(ctypes.get_last_error())
        try:
            timestamps = [wintypes.FILETIME() for _ in range(4)]
            if not get_times(handle, *map(ctypes.byref, timestamps)):
                raise ctypes.WinError(ctypes.get_last_error())
            return 100 * sum(
                (stamp.dwHighDateTime << 32) | stamp.dwLowDateTime
                for stamp in timestamps[2:]
            )
        finally:
            close_handle(handle)

    return sample


def response_snapshot(port):
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
    try:
        connection.request("GET", benchmark.PATH)
        response = connection.getresponse()
        return {
            "status": response.status,
            "headers": {
                name.lower(): value
                for name, value in response.getheaders()
                if name.lower() != "date"
            },
            "body": response.read().decode("utf-8"),
        }
    finally:
        connection.close()


def profile_trials(servers, order, repeats, request_multiplier):
    output = {}
    clocks = {label: process_cpu_sampler(server.process) for label, server in servers.items()}
    for workers, per_worker in REQUESTS_PER_WORKER.items():
        trials = {label: [] for label in order}
        for label in order:
            benchmark.http_trial(servers[label].port, workers, min(per_worker, 8), False)
        for index in range(repeats):
            for label in order if index % 2 == 0 else order[::-1]:
                clock = clocks[label]
                server_start = clock()
                client_start = time.process_time_ns()
                result = benchmark.http_trial(
                    servers[label].port, workers, per_worker * request_multiplier, False
                )
                client_ns = time.process_time_ns() - client_start
                server_ns = clock() - server_start
                requests = result["requests"]
                if requests != workers * per_worker * request_multiplier or result["connections_closed"]:
                    raise RuntimeError(f"Unexpected keep-alive request or closure count for {label}")
                result["server_cpu_us_per_request"] = server_ns / requests / 1000
                result["client_cpu_us_per_request"] = client_ns / requests / 1000
                trials[label].append(result)
        output[str(workers)] = trials
    return output


def compare(binaries, order, repeats, request_multiplier, profile_only):
    probes = {label: benchmark.PROBES[label] for label in STARTUP_PROBES}
    with tempfile.TemporaryDirectory(prefix="fxserver-http-profile-") as directory, ExitStack() as stack:
        servers = {}
        snapshots = {}
        for label in order:
            root = Path(directory) / label
            names = benchmark.write_fixtures(root, probes)
            servers[label], _ = benchmark.launch(
                stack, binaries[label], root, names, "unused-local", stock=False
            )
            snapshots[label] = response_snapshot(servers[label].port)

        lua = {}
        for probe in probes:
            samples = {label: servers[label].lua_samples(probe) for label in order}
            checksums = {checksum for series in samples.values() for _, checksum in series}
            if len(checksums) != 1:
                raise RuntimeError(f"Mismatched Lua checksums for {probe}: {sorted(checksums)}")
            lua[probe] = {
                "checksum": checksums.pop(),
                "milliseconds": {
                    label: [elapsed for elapsed, _ in series] for label, series in samples.items()
                },
            }

        return {
            "launch_order": order,
            "http": {} if profile_only else benchmark.run_http(servers, order),
            "responses": snapshots,
            "lua": lua,
            "keep_alive_cpu": profile_trials(servers, order, repeats, request_multiplier),
        }


def main():
    parser = argparse.ArgumentParser(description="Compare two Windows Rust release builds and their HTTP CPU costs.")
    parser.add_argument("reference", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--repeats", type=int, default=7)
    parser.add_argument("--request-multiplier", type=int, default=16)
    parser.add_argument("--profile-only", action="store_true", help="skip the standard HTTP matrix")
    args = parser.parse_args()
    if sys.platform != "win32":
        parser.error("the CPU profiler requires Windows")
    binaries = {"reference": args.reference.resolve(), "candidate": args.candidate.resolve()}
    if not all(binary.is_file() for binary in binaries.values()):
        parser.error("supply both Rust release executables")
    if min(args.repeats, args.request_multiplier) < 1:
        parser.error("--repeats and --request-multiplier must be positive")

    campaigns = []
    order = tuple(binaries)
    for launch_order in (order, order[::-1]):
        campaign = compare(
            binaries, launch_order, args.repeats, args.request_multiplier, args.profile_only
        )
        campaigns.append(campaign)
        for workers, trials in campaign["keep_alive_cpu"].items():
            for label in order:
                samples = trials[label]
                throughput = statistics.median(trial["req_per_sec"] for trial in samples)
                server_cpu = statistics.median(trial["server_cpu_us_per_request"] for trial in samples)
                client_cpu = statistics.median(trial["client_cpu_us_per_request"] for trial in samples)
                print(
                    f"{workers} workers, {label}: {throughput:.0f} req/s, "
                    f"{server_cpu:.1f} server and {client_cpu:.1f} client CPU us/request",
                    flush=True,
                )
    args.output.write_text(json.dumps(campaigns, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
