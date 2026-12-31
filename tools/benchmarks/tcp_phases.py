import argparse
import hashlib
import json
import os
import re
import subprocess
import tempfile
from contextlib import ExitStack
from pathlib import Path
from statistics import median

import server_benchmark
from timer_benchmark import process_cycles


def sample(driver, server, workers, count):
    before = process_cycles(server.process.pid)
    output = subprocess.check_output([driver, str(server.port), str(workers), str(count)], timeout=45)
    cycles = process_cycles(server.process.pid) - before
    duration, body, *rows = output.splitlines()
    if len(rows) != workers * count or json.loads(body)["hostname"] != "Parity benchmark":
        raise RuntimeError("Unexpected response or sample count")
    result = {
        "requests": len(rows),
        "req_per_sec": round(len(rows) * 1e9 / int(duration), 2),
        "server_cycles_per_request": round(cycles / (len(rows) + 1)),
        "sha256": hashlib.sha256(body).hexdigest(),
    }
    columns = zip(*(map(int, row.split()) for row in rows), strict=True)
    for name, values in zip(("connect", "first_byte_after_connect", "total"), columns, strict=True):
        ordered = sorted(values)
        result[name + "_ns"] = [median(ordered), ordered[(95 * len(rows) + 99) // 100 - 1]]
    return result


def main():
    parser = argparse.ArgumentParser(description="Measure fresh HTTP/1.1 connections on Windows loopback")
    parser.add_argument("output", type=Path)
    parser.add_argument("binaries", type=Path, nargs="+")
    parser.add_argument("--stock", type=Path, help="Also measure the original FXServer.exe")
    parser.add_argument("--rounds", type=int, default=12)
    parser.add_argument("--workers", type=int, default=8)
    parser.add_argument("--count", type=int, default=200)
    args = parser.parse_args()
    stock = args.stock.resolve(strict=True) if args.stock else None
    key = os.environ.get("CFX_BENCH_LICENSE_KEY", "") if stock else "unused-local-marker"
    if stock and not re.fullmatch(r"cfxk_[A-Za-z0-9_-]+", key):
        parser.error("Set CFX_BENCH_LICENSE_KEY for the original server")
    binaries = [p.resolve(strict=True) for p in args.binaries] + ([stock] if stock else [])
    data = {binary.stem: [] for binary in binaries}
    if len(data) != len(binaries) or min(args.rounds, args.workers, args.count) < 1:
        parser.error("Use distinct executable names and positive counts")
    with tempfile.TemporaryDirectory() as directory, ExitStack() as stack:
        driver = Path(directory) / "phases.exe"
        source = Path(__file__).with_suffix(".rs")
        subprocess.run(["rustc", "--edition=2024", "-O", source, "-o", driver], check=True)
        servers = {}
        for binary in binaries:
            root = Path(directory) / binary.stem
            root.mkdir()
            servers[binary.stem], _ = server_benchmark.launch(
                stack, binary, root, [], key, binary == stock
            )
        names = list(servers)
        expected = {}
        for i in range(args.rounds + 1):
            for name in names if i % 2 == 0 else names[::-1]:
                row = sample(driver, servers[name], args.workers, args.count)
                if expected.setdefault(name, row["sha256"]) != row["sha256"]:
                    raise RuntimeError("The /dynamic.json body changed")
                if i:
                    data[name].append(row)
        args.output.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
    for name, rows in data.items():
        summary = {}
        for key in ("req_per_sec", "server_cycles_per_request"):
            summary[key] = round(median(row[key] for row in rows), 2)
        for key in ("connect_ns", "first_byte_after_connect_ns", "total_ns"):
            summary[key] = [median(row[key][i] for row in rows) for i in (0, 1)]
        print(name, summary)


if __name__ == "__main__":
    main()
