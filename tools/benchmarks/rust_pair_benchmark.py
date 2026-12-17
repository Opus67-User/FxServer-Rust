import argparse
import json
import statistics
import tempfile
from contextlib import ExitStack
from pathlib import Path

import server_benchmark as benchmark


def repeat_connections(servers):
    results = {}
    order = list(servers)
    for server in servers.values():
        benchmark.http_trial(server.port, 8, 8, True)
    for per_worker in (40, 200):
        samples = results[f"new_tcp/8/{per_worker}"] = {name: [] for name in servers}
        for i in range(12):
            for name in order if i % 2 == 0 else order[::-1]:
                samples[name].append(benchmark.http_trial(servers[name].port, 8, per_worker, True))
    return results


def main():
    parser = argparse.ArgumentParser(description="Compare two Rust releases with the Lua and HTTP suites")
    parser.add_argument("output", type=Path)
    parser.add_argument("binaries", type=Path, nargs=2)
    parser.add_argument("--tcp-control", action="store_true", help="Repeat fresh TCP connections at eight workers")
    args = parser.parse_args()
    binaries = [path.resolve(strict=True) for path in args.binaries]
    if binaries[0].stem == binaries[1].stem:
        parser.error("Use distinct executable names for the two builds")
    with tempfile.TemporaryDirectory() as directory, ExitStack() as stack:
        servers = {}
        results = {}
        for index, binary in enumerate(binaries):
            name = binary.stem
            root = Path(directory) / f"case-{index}"
            names = benchmark.write_fixtures(root, benchmark.PROBES)
            server, _ = benchmark.launch(stack, binary, root, names, "unused-local-marker", False)
            servers[name] = server
            samples = {key: server.lua_samples(key) for key in benchmark.PROBES}
            results[name] = samples
            print(name, {key: round(statistics.median(row[0] for row in rows), 3)
                         for key, rows in samples.items()}, flush=True)
        for key in benchmark.PROBES:
            checksums = {row[1] for samples in results.values() for row in samples[key]}
            if len(checksums) != 1:
                raise RuntimeError(f"Different checksums for {key}: {checksums}")
        http = repeat_connections(servers) if args.tcp_control else benchmark.run_http(servers, list(servers))
        args.output.write_text(json.dumps({"lua": results, "http": http}, indent=2) + "\n", encoding="utf-8")
        for key, trials in http.items():
            print(key, {name: round(statistics.median(row["req_per_sec"] for row in rows))
                        for name, rows in trials.items()})


if __name__ == "__main__":
    main()
