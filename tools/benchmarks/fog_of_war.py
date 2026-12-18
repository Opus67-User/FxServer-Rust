import argparse
import http.client
import json
import os
import re
import shutil
import statistics
import subprocess
import tempfile
import time
from pathlib import Path

import psutil

from startup_stream_benchmark import listening, request


def profile(directory, collision, dictionary, magic):
    with collision.open("rb") as source:
        if source.read(8) != magic:
            raise ValueError(f"{collision} must be a {magic.decode()} map")
    (directory / "resources").mkdir(parents=True)
    target = directory / "fog-of-war.bin"
    try:
        os.link(collision, target)
    except OSError:
        shutil.copyfile(collision, target)
    shutil.copyfile(dictionary, directory / "dictionary.bin")
    (directory / "server.toml").write_text(
        "bind = '127.0.0.1:0'\nlocal_game = true\nlocal_onesync = true\n"
        "local_onesync_big = true\nlocal_onesync_extended_ids = true\n"
        "local_onesync_population = false\nonesync_dictionary = 'dictionary.bin'\n"
        "resources_dir = 'resources'\nstart_resources = []\n",
        encoding="utf-8",
    )
    return directory


def trial(binary, directory, enabled):
    args = [binary, "server.toml", "+set", "sv_enableFogOfWar", str(enabled).lower()]
    lines = []
    start = time.perf_counter()
    with subprocess.Popen(args, cwd=directory, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          stderr=subprocess.STDOUT) as process:
        try:
            server = psutil.Process(process.pid)
            port, _ = listening(process, False, lines)
            connection = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
            try:
                status = request(connection, "GET", "/dynamic.json")
                ready = time.perf_counter() - start
            finally:
                connection.close()
            memory = server.memory_info()
            cpu = server.cpu_times()
            if json.loads(status)["clients"] != 0:
                raise RuntimeError("Unexpected client on the isolated listener")
            counts = re.findall(rb"(\d+) opaque triangles from (\d+) surfaces", b"".join(lines))
            if len(counts) != int(enabled):
                raise RuntimeError("Unexpected collision loading state")
            process.communicate(b"quit\n", timeout=10)
            if process.returncode:
                raise RuntimeError(f"Server exit code {process.returncode}")
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()
    return {
        "ready_ms": round(ready * 1000, 3),
        "cpu_ms": round((cpu.user + cpu.system) * 1000, 3),
        "rss": memory.rss,
        "peak_rss": getattr(memory, "peak_wset", None),
        "private": getattr(memory, "private", None),
        "counts": list(map(int, counts[0])) if counts else None,
    }


def main():
    parser = argparse.ArgumentParser(description="Compare isolated OneSync collision startup and process memory.")
    parser.add_argument("output", type=Path)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("--raw", type=Path, required=True)
    parser.add_argument("--packed", type=Path, required=True)
    parser.add_argument("--dictionary", type=Path, required=True)
    parser.add_argument("--rounds", default=3, type=int)
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("--rounds must be positive")
    before = args.before.resolve(strict=True)
    after = args.after.resolve(strict=True)
    with tempfile.TemporaryDirectory() as temporary:
        root = Path(temporary)
        raw = profile(root / "raw", args.raw, args.dictionary, b"FXLOS001")
        packed = profile(root / "packed", args.packed, args.dictionary, b"FXLOS002")
        trial(before, raw, False)
        trial(after, packed, False)
        cases = {
            "off_before": (before, raw, False),
            "raw_before": (before, raw, True),
            "raw_after": (after, raw, True),
            "packed_after": (after, packed, True),
            "off_after": (after, packed, False),
        }
        results = {case: [] for case in cases}
        for index in range(args.rounds):
            for case in cases if index % 2 == 0 else reversed(cases):
                result = trial(*cases[case])
                results[case].append(result)
                print(index + 1, case, result, flush=True)
    counts = {tuple(row["counts"]) for rows in results.values() for row in rows if row["counts"]}
    if len(counts) != 1:
        raise RuntimeError(f"Different source or opaque counts: {counts}")
    sizes = {"raw": args.raw.stat().st_size, "packed": args.packed.stat().st_size}
    with args.output.open("x", encoding="utf-8") as file:
        json.dump({"bytes": sizes, "trials": results}, file, indent=2)
        file.write("\n")
    for case, rows in results.items():
        print(case, {key: statistics.median(row[key] for row in rows) for key in ("ready_ms", "cpu_ms", "rss")})


if __name__ == "__main__":
    main()
