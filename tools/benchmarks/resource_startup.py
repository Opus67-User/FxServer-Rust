import argparse
import hashlib
import json
import os
import re
import struct
import tempfile
from collections import Counter
from pathlib import Path
from statistics import median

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


def measure(binary, root, case, node, inputs):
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
    with running(binary, root, names, case, workdir=work, toml=config, startup_lines=lines) as (_, conn, _, row):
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


def main():
    parser = argparse.ArgumentParser(description="Compare Windows release startup through the first /info.json")
    parser.add_argument("output", type=Path)
    parser.add_argument("binaries", type=Path, nargs=2)
    parser.add_argument("--node", type=Path)
    parser.add_argument("--rounds", type=int, default=7)
    parser.add_argument("--cases", choices=CASES, nargs="+", default=CASES)
    args = parser.parse_args()
    binaries = [path.resolve(strict=True) for path in args.binaries]
    if not __debug__ or binaries[0].stem == binaries[1].stem or args.rounds < 1:
        parser.error("Use assertions, positive rounds and distinct executable names")
    if any(case.startswith("node") for case in args.cases):
        if not args.node:
            parser.error("Provide --node for JavaScript cases")
        args.node = args.node.resolve(strict=True)
    os.environ["FXSERVER_STARTUP_PROFILE"] = "1"
    results = {}
    for case in args.cases:
        series = results[case] = {binary.stem: [] for binary in binaries}
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            inputs = fixture(root, case)
            for i in range(args.rounds + 1):
                for binary in binaries if i % 2 else binaries[::-1]:
                    row = measure(binary, root, case, args.node, inputs)
                    if i:
                        series[binary.stem].append(row)
        if case.startswith("rpf"):
            assert len({row["sha1"] for rows in series.values() for row in rows}) == 1
        args.output.write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")
        for name, rows in series.items():
            print(case, name, {k: round(median(r[k] for r in rows), 3) for k in rows[0] if k != "sha1"}, flush=True)


if __name__ == "__main__":
    main()
