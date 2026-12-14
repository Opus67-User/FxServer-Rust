import argparse
import json
import os
import re
import tempfile
import time
from contextlib import ExitStack
from pathlib import Path

import server_benchmark as benchmark


def main():
    parser = argparse.ArgumentParser(description="Compare prepared standalone servers with 128 Lua resources")
    parser.add_argument("--stock", required=True, type=Path)
    parser.add_argument("--rust", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    key = os.environ.get("CFX_BENCH_LICENSE_KEY", "")
    if not re.fullmatch(r"cfxk_[A-Za-z0-9_-]+", key):
        parser.error("Set CFX_BENCH_LICENSE_KEY for the original server")
    servers = {"stock": args.stock.resolve(strict=True), "rust": args.rust.resolve(strict=True)}
    timings = {name: [] for name in servers}
    for trial in range(6):
        for name in servers if trial % 2 == 0 else reversed(servers):
            with tempfile.TemporaryDirectory() as folder, ExitStack() as stack:
                root = Path(folder)
                resources = [f"startup_{i:03}" for i in range(128)]
                for resource in resources:
                    path = root / "resources" / resource
                    path.mkdir(parents=True)
                    (path / "fxmanifest.lua").write_text(
                        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'server.lua'\n", encoding="utf-8"
                    )
                    (path / "server.lua").write_text(
                        f"print('[server-bench] {resource} end 1')\n", encoding="utf-8"
                    )
                start = time.perf_counter_ns()
                server, _ = benchmark.launch(stack, servers[name], root, resources, key, name == "stock")
                elapsed = (time.perf_counter_ns() - start) / 1e6
                if any(server.events[resource, "end"][1] != "1" for resource in resources):
                    raise RuntimeError("Unexpected startup marker")
                if trial:
                    timings[name].append(elapsed)
                print(trial, name, round(elapsed, 1), flush=True)
    args.output.write_text(json.dumps(timings, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
