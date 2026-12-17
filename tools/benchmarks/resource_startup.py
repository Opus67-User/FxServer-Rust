import argparse
import hashlib
import json
import os
import re
import shutil
import struct
import tempfile
from collections import Counter
from pathlib import Path
from statistics import median
from urllib.parse import quote

from stream_pack_benchmark import sources
from resource_performance import MANIFEST, request, running


CASES = ("lua128", "node1_first", "node1", "node8", "rpf32", "rpf256", "rpf1024")
ARCHIVE_MANIFEST = (MANIFEST + "files {'ui/*.bin'}\n").encode()


def fixture(root, case):
    count = 8 if case.startswith("node") else 128 if case == "lua128" else 1
    names = [f"probe{i:03}" for i in range(count)]
    markers = []
    payload = None
    for i, name in enumerate(names):
        directory = root / "resources" / name
        directory.mkdir(parents=True)
        manifest = MANIFEST + "server_only 'yes'\n"
        if case.startswith("rpf"):
            n = int(case[3:])
            (directory / "ui").mkdir()
            (directory / "fxmanifest.lua").write_bytes(ARCHIVE_MANIFEST)
            payload = b"".join(hashlib.sha256(j.to_bytes(4, "little")).digest() * 64 for j in range(2048))
            size = len(payload) // n
            for j in range(n):
                (directory / "ui" / f"part{j:04}.bin").write_bytes(payload[j * size:(j + 1) * size])
            continue
        if case == "lua128":
            manifest += "server_script 'unit000.lua'\n"
            (directory / "unit000.lua").write_text(
                "local n=GetCurrentResourceName();assert(GetNumResources()==128);print('AUDITED_'..n)"
            )
            markers.append(name)
        elif i < int(case[4]):
            manifest += "server_script 'unit.js'\n"
            (directory / "unit.js").write_text("console.log('AUDITED_' + GetCurrentResourceName());")
            markers.append(name)
        (directory / "fxmanifest.lua").write_text(manifest)
    return names, markers, payload


def verify_archive(conn, count, payload):
    reply = request(conn, "POST", "/client", "method=initConnect&name=Perf&guid=42&protocol=12&gameName=gta5")
    headers = {"X-CitizenFX-Token": json.loads(reply)["token"]}
    config = request(conn, "POST", "/client", "method=getConfiguration&resources=probe000", headers)
    resource = json.loads(config)["resources"][0]
    archive = request(conn, "GET", "/files/probe000/resource.rpf", headers=headers)
    digest = hashlib.sha1(archive).hexdigest()
    assert digest == resource["files"]["resource.rpf"]
    magic, offset, entries = struct.unpack_from("<4sII", archive)
    assert magic == b"RPF2" and entries == count + 3 and offset % 2048 == 0
    assert archive[offset:offset + 2048] == ARCHIVE_MANIFEST.ljust(2048, b"\x00")
    assert archive[offset + 2048:] == payload
    for i in range(count):
        start, size, pos, size2 = struct.unpack_from("<4I", archive, 2048 + 16 * (i + 3))
        name_at = 2048 + 16 * entries + start
        assert archive[name_at:archive.index(b"\x00", name_at)] == f"part{i:04}.bin".encode()
        assert size == size2 == len(payload) // count and pos == offset + 2048 + size * i
    return digest


def measure(binary, root, case, node, inputs, process_memory=False):
    names, markers, payload = inputs
    config = (
        'bind="127.0.0.1:0"\nlocal_game=true\nresources_dir=' + json.dumps(str(root / "resources"))
        + "\nstart_resources=" + json.dumps(names) + "\n"
    )
    if case.startswith("node"):
        config += "node_executable=" + json.dumps(str(node)) + "\n"
    work = None
    if case != "node1_first":
        work = root / binary.stem
        work.mkdir(exist_ok=True)
    lines = []
    with running(binary, root, names, case, workdir=work, toml=config, startup_lines=lines) as (proc, conn, _, row):
        if process_memory:
            import psutil

            memory = psutil.Process(proc.pid).memory_full_info()
            row.update(rss_mib=memory.rss / 1048576, uss_mib=memory.uss / 1048576)
            if hasattr(memory, "private"):
                row["private_mib"] = memory.private / 1048576
        log = b"".join(lines)
        assert Counter(s.decode() for s in re.findall(rb"AUDITED_(probe\d+)", log)) == Counter(markers)
        assert b"could not load script" not in log and b"Couldn't start" not in log
        total = next(line for line in lines if b"Startup profile resources=" in line)
        row.update({k.decode(): float(v) for k, v in re.findall(rb"(\w+_ms)=([\d.]+)", total)})
        if payload is not None:
            assert row["assets_ms"] > 0
            row["sha1"] = verify_archive(conn, int(case[3:]), payload)
        else:
            assert row["natives_ms"] > 0 and row["assets_ms"] == 0
    return row


def stream_snapshot(conn, files, removed):
    reply = request(conn, "POST", "/client", "method=initConnect&name=Perf&guid=42&protocol=12&gameName=gta5")
    headers = {"X-CitizenFX-Token": json.loads(reply)["token"]}
    body = "method=getConfiguration&resources=" + ";".join(files)
    config = json.loads(request(conn, "POST", "/client", body, headers))
    snapshot = {}
    for resource in config["resources"]:
        name = resource["name"]
        entries = resource["streamFiles"]
        assert entries.keys() == files[name].keys(), name
        snapshot[name] = {key: (entry["size"], entry["hash"]) for key, entry in entries.items()}
        for key in sorted(files[name])[:2]:
            data = request(conn, "GET", f"/files/{name}/{quote(key, safe='')}", headers=headers)
            assert data == files[name][key].read_bytes()
            assert snapshot[name][key] == (len(data), hashlib.sha1(data).hexdigest())
        if name in removed:
            conn.request("GET", f"/files/{name}/{quote(removed[name], safe='')}", headers=headers)
            response = conn.getresponse()
            response.read()
            assert response.status == 404, response.status
    assert snapshot.keys() == files.keys()
    return snapshot


def profile_streams(binary, root, labels, output, rounds):
    files = sources(root / "resources", labels)
    assert all(len(paths) >= 2 for paths in files.values())
    removed = {}
    rows = []
    for trial in range(rounds):
        with tempfile.TemporaryDirectory(dir=root) as work:
            for phase in ["clean", "reused"] + (["changed", "deleted"] if trial == rounds - 1 else []):
                if phase == "changed":
                    for name, paths in files.items():
                        key = min(paths)
                        path = paths[key]
                        data = path.read_bytes()
                        data = data[:-1] + bytes([data[-1] ^ 1])
                        path.write_bytes(data)
                        expected[name][key] = (len(data), hashlib.sha1(data).hexdigest())
                if phase == "deleted":
                    for name, paths in files.items():
                        key = removed[name] = sorted(paths)[1]
                        paths.pop(key).unlink()
                        del expected[name][key]
                lines = []
                with running(binary, root, list(labels), "streams", workdir=Path(work),
                             startup_lines=lines) as (_, conn, _, row):
                    timings = {}
                    for line in lines:
                        match = re.search(rb'Startup profile resource="(probe\d+)"', line)
                        if match:
                            label = labels[match[1].decode()]
                            times = {k.decode(): float(v) for k, v in re.findall(rb"(\w+_ms)=([\d.]+)", line)}
                            if not {"discovery_ms", "streams_ms"} <= times.keys():
                                raise ValueError("Binary lacks separate discovery and stream timings")
                            times["script_init_ms"] = round(
                                times["vm_ms"] + times["natives_ms"] + times["scripts_ms"], 3
                            )
                            timings[label] = times
                    assert not any(b"could not load script" in line or b"Couldn't start" in line for line in lines)
                    assert set(timings) == set(labels.values()), timings
                    snapshot = stream_snapshot(conn, files, removed)
                    if not rows:
                        expected = snapshot
                    assert expected == snapshot, phase
                packs = {p: p.stat().st_mtime_ns for p in Path(work).rglob("*.pack")}
                if phase == "clean":
                    assert packs, "No stream packs created; provide a larger resource"
                    initial = packs
                if phase == "reused":
                    assert initial == packs, "Stream packs were rebuilt"
                row.update(phase=phase, resources=timings, packs=len(packs),
                           streams=sum(map(len, files.values())))
                rows.append(row)
                output.write_text(json.dumps(rows, indent=2) + "\n", encoding="utf-8")
                print(row, flush=True)
    print("discovery_ms covers per-resource lookup and path checks. assets_ms excludes stream preparation.")
    for phase in ("clean", "reused"):
        for stage in ("discovery_ms", "manifest_ms", "script_init_ms", "streams_ms",
                      "vm_ms", "natives_ms", "scripts_ms", "assets_ms"):
            times = {label: median(row["resources"][label][stage] for row in rows if row["phase"] == phase)
                     for label in labels.values()}
            ranked = sorted(times.items(), key=lambda item: -item[1])
            print(phase, stage, [(label, round(value, 4)) for label, value in ranked])


def stream_cases(binary, directories, output, rounds):
    with tempfile.TemporaryDirectory() as work:
        root = Path(work)
        labels = {}
        for index, source in enumerate(directories):
            name = f"probe{index:03}"
            labels[name] = source.name
            destination = root / "resources" / name
            shutil.copytree(source, destination, symlinks=True)
            if any(path.is_symlink() or path.is_junction() for path in destination.rglob("*")):
                raise ValueError("Use self-contained resource directories")
        profile_streams(binary, root, labels, output, rounds)


def main():
    parser = argparse.ArgumentParser(description="Compare release startup through the first /info.json")
    parser.add_argument("output", type=Path)
    parser.add_argument("binaries", type=Path, nargs="+")
    parser.add_argument("--streams", nargs="+", type=Path, help="Copy and profile trusted local stream resources")
    parser.add_argument("--node", type=Path)
    parser.add_argument("--rounds", type=int, default=7)
    parser.add_argument("--process-memory", action="store_true",
                        help="Measure the server process at readiness with psutil, excluding child processes")
    parser.add_argument("--cases", choices=CASES, nargs="+", default=CASES)
    args = parser.parse_args()
    binaries = [path.resolve(strict=True) for path in args.binaries]
    os.environ["FXSERVER_STARTUP_PROFILE"] = "1"
    if args.streams:
        if args.process_memory:
            parser.error("--process-memory is only available for paired startup trials")
        if (not __debug__ or len(binaries) != 1 or args.rounds < 1 or len(args.streams) > 10
                or len({p.name for p in args.streams}) != len(args.streams)):
            parser.error("Use assertions, positive rounds, one binary and up to ten distinct resources")
        return stream_cases(binaries[0], args.streams, args.output, args.rounds)
    if not __debug__ or len(binaries) != 2 or binaries[0].stem == binaries[1].stem or args.rounds < 1:
        parser.error("Use assertions, positive rounds and distinct executable names")
    if any(case.startswith("node") for case in args.cases):
        if not args.node:
            parser.error("Provide --node for JavaScript cases")
        args.node = args.node.resolve(strict=True)
    results = {}
    for case in args.cases:
        series = results[case] = {binary.stem: [] for binary in binaries}
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            inputs = fixture(root, case)
            for i in range(args.rounds + 1):
                for binary in binaries if i % 2 else binaries[::-1]:
                    row = measure(binary, root, case, args.node, inputs, args.process_memory)
                    if i:
                        series[binary.stem].append(row)
        if case.startswith("rpf"):
            assert len({row["sha1"] for rows in series.values() for row in rows}) == 1
        args.output.write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")
        for name, rows in series.items():
            print(case, name, {k: round(median(r[k] for r in rows), 3) for k in rows[0] if k != "sha1"}, flush=True)


if __name__ == "__main__":
    main()
