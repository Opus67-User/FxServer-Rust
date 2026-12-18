import argparse
import hashlib
import json
import os
import re
import tempfile
import time
from contextlib import ExitStack
from math import ceil
from pathlib import Path
from statistics import median
from unittest.mock import patch

from resource_performance import MANIFEST, request, running


LAYOUTS = {
    "scalar": "server_script 'first.lua'\nserver_script 'last.lua'",
    "lists": "server_scripts {'first.lua', 'last.lua'}",
    "comment": "-- setup\nserver_script 'first.lua'\nserver_script 'last.lua'",
    "dynamic": "local files = {'first.lua', 'last.lua'}\nserver_scripts(files)",
}


def write_catalog(root, layout):
    manifest = MANIFEST + "server_only 'yes'\n" + LAYOUTS[layout] + "\n"
    for i in range(512):
        folder = root / "resources" / f"probe{i:03}"
        folder.mkdir(parents=True)
        (folder / "fxmanifest.lua").write_text(manifest, encoding="utf-8")
    probe = root / "resources/probe000"
    (probe / "first.lua").write_text("seen = (seen or 0) + 1", encoding="utf-8")
    return probe


def manifests(binaries, rounds, layout):
    with tempfile.TemporaryDirectory() as work, patch.dict(os.environ, FXSERVER_STARTUP_PROFILE="1"):
        root = Path(work)
        probe = write_catalog(root, layout)
        (probe / "last.lua").write_text(
            "assert(seen == 1 and GetNumResources() == 512) "
            "assert(GetNumResourceMetadata('probe511', 'server_script') == 2) "
            "assert(GetResourceMetadata('probe511', 'server_script', 0) == 'first.lua') "
            "assert(GetResourceMetadata('probe511', 'server_script', 1) == 'last.lua') "
            "print('ORDER_OK')",
            encoding="utf-8",
        )
        rows = {b.stem: [] for b in binaries}
        for i in range(rounds + 1):
            for binary in binaries if i % 2 else binaries[::-1]:
                lines = []
                with running(binary, root, ["probe000"], layout, discovered=512, startup_lines=lines) as run:
                    row = run[3]
                    output = b"".join(lines)
                    if output.count(b"ORDER_OK") != 1 or b"error" in output.lower():
                        raise ValueError(output[-1500:])
                    total = next(line for line in lines if b"Startup profile resources=" in line)
                    row["manifest_ms"] = float(re.search(rb"manifest_ms=([\d.]+)", total)[1])
                    if i:
                        rows[binary.stem].append(row)
        return rows


def filters(binaries, rounds, counts, packages):
    with tempfile.TemporaryDirectory() as work, ExitStack() as stack:
        root = Path(work)
        names = [f"probe{i:03}" for i in range(packages)]
        for name in names:
            folder = root / "resources" / name
            folder.mkdir(parents=True)
            (folder / "fxmanifest.lua").write_text(MANIFEST, encoding="utf-8")
        servers = {}
        for binary in binaries:
            _, conn, _, _ = stack.enter_context(running(binary, root, names, "filters"))
            init = "method=initConnect&name=Perf&guid=42&protocol=12&gameName=gta5"
            reply = request(conn, "POST", "/client", init)
            servers[binary.stem] = conn, {"X-CitizenFX-Token": json.loads(reply)["token"]}
        rows = {}
        for count in counts:
            body = "method=getConfiguration&resources=" + ";".join(reversed(names[:count]))
            expected = {}
            samples = {b.stem: [] for b in binaries}
            digests = set()
            for name, (conn, headers) in servers.items():
                sample = request(conn, "POST", "/client", body, headers)
                if not sample.endswith(b"\r\n"):
                    raise ValueError("Missing CRLF")
                config = json.loads(sample)
                assert [entry["name"] for entry in config["resources"]] == names[:count]
                address = f"http://127.0.0.1:{conn.port}/files"
                assert config["fileServer"] == address
                digests.add(hashlib.sha256(sample.replace(address.encode(), b"<local>")).hexdigest())
                expected[name] = sample
                if count < packages:
                    tricky = body + f";{names[count].upper()};probe001;missing;;{names[count]}"
                    assert request(conn, "POST", "/client", tricky, headers) == sample
            assert len(digests) == 1
            rows[str(count)] = {"normalized_sha256": digests.pop(), "samples": samples}
            for i in range(rounds + 1):
                for binary in binaries if i % 2 else binaries[::-1]:
                    name = binary.stem
                    conn, headers = servers[name]
                    times = []
                    for _ in range(100):
                        start = time.perf_counter_ns()
                        response = request(conn, "POST", "/client", body, headers)
                        times.append((time.perf_counter_ns() - start) / 1000)
                        if response != expected[name]:
                            raise ValueError("Configuration changed")
                    if i:
                        samples[name].append({
                            "median_us": median(times),
                            "p95_us": sorted(times)[ceil(0.95 * len(times)) - 1],
                        })
        return rows


def main():
    parser = argparse.ArgumentParser(description="Compare manifest discovery and filtered configurations")
    parser.add_argument("output", type=Path)
    parser.add_argument("binaries", type=Path, nargs=2)
    parser.add_argument("--rounds", type=int, default=12)
    parser.add_argument("--filter-packages", type=int, default=512)
    parser.add_argument("--filter-counts", type=int, nargs="+")
    parser.add_argument("--cases", choices=[*LAYOUTS, "filters"], nargs="+", default=[*LAYOUTS, "filters"])
    args = parser.parse_args()
    binaries = [p.resolve(strict=True) for p in args.binaries]
    if not __debug__ or args.rounds < 1 or len({p.stem for p in binaries}) != 2:
        parser.error("Use distinct names and positive rounds with assertions on")
    if not 2 <= args.filter_packages <= 512:
        parser.error("Use between 2 and 512 filter packages")
    counts = args.filter_counts or [n for n in (2, 10, 128) if n < args.filter_packages] + [args.filter_packages]
    if len(set(counts)) != len(counts) or not all(2 <= n <= args.filter_packages for n in counts):
        parser.error("Use distinct filter counts between 2 and the package count")
    rows = {}
    for case in args.cases:
        if case == "filters":
            rows[case] = filters(binaries, args.rounds, counts, args.filter_packages)
            for count, values in rows[case].items():
                medians = {k: median(r["median_us"] for r in v) for k, v in values["samples"].items()}
                print("filtered names", count, "us", medians)
        else:
            rows[case] = manifests(binaries, args.rounds, case)
            print(case, "ready ms", {k: median(r["ready_ms"] for r in v) for k, v in rows[case].items()})
        args.output.write_text(json.dumps(rows, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
