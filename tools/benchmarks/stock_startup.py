import argparse
import json
import os
import re
import tempfile
import time
from contextlib import ExitStack
from pathlib import Path
from statistics import median

import psutil

import server_benchmark as benchmark


CASES = ("lua", "javascript", "stream")
STREAM_FILES = 2_000
STREAM_BYTES = 512 * 1024


def fixture(root, case):
    names = [f"startup_{i:03}" for i in range({"lua": 128, "javascript": 8, "stream": 4}[case])]
    for name in names:
        path = root / "resources" / name
        path.mkdir(parents=True)
        script = "server.js" if case == "javascript" else "server.lua"
        call = "console.log" if case == "javascript" else "print"
        (path / "fxmanifest.lua").write_text(
            f"fx_version 'cerulean'\ngame 'gta5'\nserver_script '{script}'\n", encoding="utf-8"
        )
        (path / script).write_text(f"{call}('[server-bench] {name} end 1')\n", encoding="utf-8")
        if case == "stream":
            (path / "stream").mkdir()
            for i in range(STREAM_FILES // len(names)):
                (path / "stream" / f"{name}_{i:04}.ytd").write_bytes(os.urandom(STREAM_BYTES))
    return names


def memory_mib(process):
    root = psutil.Process(process.pid)
    return sum(item.memory_full_info().uss for item in [root, *root.children(recursive=True)]) / 1048576


def start(binary, root, names, key, stock, pause):
    if stock:
        time.sleep(pause)
    with ExitStack() as stack:
        begin = time.perf_counter_ns()
        server, _ = benchmark.launch(stack, binary, root, names, key, stock)
        elapsed = (time.perf_counter_ns() - begin) / 1e6
        if any(server.events[name, "end"][1] != "1" for name in names):
            raise RuntimeError("Unexpected startup marker")
        time.sleep(2)
        return {"ready_ms": elapsed, "memory_mib": memory_mib(server.process)}


def main():
    parser = argparse.ArgumentParser(description="Compare the startup and memory of the original server and this one")
    parser.add_argument("--stock", type=Path, help="Leave it out to measure only this server")
    parser.add_argument("--rust", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--cases", nargs="+", choices=CASES, default=CASES)
    parser.add_argument("--rounds", type=int, default=5)
    parser.add_argument("--pause", type=int, default=75,
                        help="Seconds before each start of the original server, so that Cfx does not refuse its license checks")
    args = parser.parse_args()
    key = os.environ.get("CFX_BENCH_LICENSE_KEY", "")
    if args.stock and not re.fullmatch(r"cfxk_[A-Za-z0-9_-]+", key):
        parser.error("Set CFX_BENCH_LICENSE_KEY for the original server")
    servers = {"rust": args.rust.resolve(strict=True)}
    if args.stock:
        servers = {"stock": args.stock.resolve(strict=True), **servers}
    results = {}
    for case in args.cases:
        rows = results[case] = {name: [] for name in servers}
        for trial in range(args.rounds + (case != "stream")):
            for name in servers if trial % 2 == 0 else reversed(servers):
                with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder:
                    root = Path(folder)
                    names = fixture(root, case)
                    row = start(servers[name], root, names, key, name == "stock", args.pause)
                    if case == "stream":
                        row["again_ms"] = start(servers[name], root, names, key, name == "stock", args.pause)["ready_ms"]
                if trial or case == "stream":
                    rows[name].append(row)
                print(case, trial, name, {key: round(value, 1) for key, value in row.items()}, flush=True)
                args.output.write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")
        for name, samples in rows.items():
            print(case, name, {key: round(median(row[key] for row in samples), 1) for key in samples[0]}, flush=True)


if __name__ == "__main__":
    main()
