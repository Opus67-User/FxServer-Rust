import argparse
import hashlib
import json
import os
import shutil
import tempfile
from pathlib import Path
from statistics import median

from resource_performance import MANIFEST, running
from startup_stream_benchmark import download


def freeroam(root, data):
    template = Path(__file__).resolve().parents[1] / "server-data"
    shutil.copytree(data / "resources", root / "resources")
    shutil.copyfile(data / "onesync-dictionary.bin", root / "onesync-dictionary.bin")
    toml = (template / "server.toml").read_text().replace("127.0.0.1:30120", "127.0.0.1:0")
    lines = (template / "server.cfg").read_text().splitlines()
    (root / "server.cfg").write_text("\n".join(line for line in lines if not line.startswith("endpoint_add_")))
    names = [line.split()[1] for line in lines if line.startswith("ensure ")]
    discovered = sum(1 for _ in (root / "resources").rglob("fxmanifest.lua"))
    return names, {"exec_cfg": "server.cfg", "toml": toml, "discovered": discovered}


def startup(root, count, vms=None, at=False, mixed=False):
    names = [f"probe{i:03}" for i in range(count)]
    for index, name in enumerate(names):
        folder = root / "resources" / name
        folder.mkdir(parents=True)
        manifest = MANIFEST + "server_only 'yes'\n"
        if mixed and index % 4 == 0:
            manifest += "local label = 'dynamic'\ndescription(label)\n"
        if index < (vms or 0):
            manifest += "server_script 'unit*.lua'\n"
            for part in range(128 // vms):
                (folder / f"unit{part:03}.lua").write_text("assert(GetCurrentResourceName())")
        (folder / "fxmanifest.lua").write_text(manifest)
    started = names[:1] if vms is None else names
    cfg = "resources/probe000/test.cfg"
    (root / cfg).write_text("".join(f"ensure {name}\n" for name in started))
    return started, {"exec_cfg": "@probe000/test.cfg" if at else cfg, "discovered": count}


def streams(root, files, mib):
    directory = root / "resources" / "probe000" / "stream"
    directory.mkdir(parents=True)
    (directory.parent / "fxmanifest.lua").write_text(MANIFEST)
    hashes = {}
    for i in range(files):
        path = directory / f"a{i:04}.ytd"
        data = i.to_bytes(2, "little") * (mib * 524288 // files)
        path.write_bytes(data)
        hashes[path.name] = hashlib.sha1(data).hexdigest()
    return hashes


def edit_stream(root, hashes):
    name = next(iter(hashes))
    path = root / "resources" / "probe000" / "stream" / name
    original = path.stat()
    data = b"x" * original.st_size
    path.write_bytes(data)
    os.utime(path, ns=(original.st_atime_ns, original.st_mtime_ns + 2_000_000_000))
    hashes[name] = hashlib.sha1(data).hexdigest()


def compare(binaries, rounds, case, *, layout=None, data=None, **startup_options):
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        hashes = streams(root, *layout) if layout else {}
        if data:
            names, options = freeroam(root, data)
        elif hashes:
            names, options = ["probe000"], {}
        else:
            names, options = startup(root, **startup_options)
        samples = {binary.stem: {} for binary in binaries}
        roots = {}
        for i, binary in enumerate(binaries):
            work = root
            if hashes:
                work = root / str(i)
                work.mkdir()
            roots[binary] = work

        def run(phase, count):
            for i in range(count):
                for binary in binaries if i % 2 == 0 else binaries[::-1]:
                    work = None if phase == "first" else roots[binary]
                    with running(binary, root, names, case, workdir=work, **options) as (_, conn, _, row):
                        if hashes:
                            row.update(download(conn, hashes))
                    if hashes and work:
                        index = work / ".fxserver-stream-index-v1"
                        row["cache_bytes"] = sum(file.stat().st_size for file in index.iterdir())
                    samples[binary.stem].setdefault(phase, []).append(row)

        if hashes:
            run("first", 3)
        run("prime", 1)
        run("warm", rounds)
        if hashes:
            edit_stream(root, hashes)
            run("edited", 1)
        for label, phases in samples.items():
            for phase in ("first", "warm"):
                if phase in phases:
                    rows = phases[phase]
                    print(case, label, phase, {k: round(median(r[k] for r in rows), 3) for k in rows[0]}, flush=True)
        return samples


def main():
    parser = argparse.ArgumentParser(description="Alternate Windows Rust builds on matched startup workloads.")
    parser.add_argument("output", type=Path)
    parser.add_argument("binaries", type=Path, nargs="+")
    parser.add_argument("--rounds", type=int, default=9)
    parser.add_argument("--suite", choices=["all", "startup", "streams", "freeroam"], default="all")
    parser.add_argument("--server-data", type=Path, help="Include a clean Freeroam setup from setup-server.ps1")
    args = parser.parse_args()
    binaries = [p.resolve(strict=True) for p in args.binaries]
    if not __debug__ or args.rounds < 1 or len({p.stem for p in binaries}) != len(binaries):
        parser.error("Use distinct executable names, positive rounds and Python without -O")
    samples = {}
    if args.suite == "freeroam" and not args.server_data:
        parser.error("Pass --server-data for the Freeroam suite")
    if args.server_data and args.suite in ("all", "freeroam"):
        samples["freeroam"] = compare(binaries, args.rounds, "freeroam", data=args.server_data)
    if args.suite in ("all", "startup"):
        for count in (128, 512):
            for at in (False, True):
                case = ("at" if at else "direct") + str(count)
                samples[case] = compare(binaries, args.rounds, case, count=count, at=at)
        samples["at_mixed"] = compare(binaries, args.rounds, "at_mixed", count=512, at=True, mixed=True)
        for vms in (0, 1, 16, 128):
            case = f"vm{vms}"
            samples[case] = compare(binaries, args.rounds, case, count=128, vms=vms)
        samples["at_vm128"] = compare(binaries, args.rounds, "at_vm128", count=128, vms=128, at=True)
    if args.suite in ("all", "streams"):
        for files, mib in ((1, 4), (256, 4), (512, 4), (1024, 4), (1024, 31), (1024, 32)):
            case = f"stream{files}_{mib}"
            samples[case] = compare(binaries, args.rounds, case, layout=(files, mib))
    args.output.write_text(json.dumps(samples, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
