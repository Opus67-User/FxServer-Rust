import argparse
import ctypes
import json
import re
import subprocess
from ctypes import wintypes
from pathlib import Path
from statistics import median


def trial(binary):
    with subprocess.Popen([binary, "--ignored", "p2_profile", "--test-threads=1", "--nocapture"],
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                          creationflags=subprocess.CREATE_NO_WINDOW) as proc:
        output, _ = proc.communicate(timeout=90)
        if proc.returncode:
            raise RuntimeError(output.decode(errors="replace"))
        cycles = ctypes.c_ulonglong()
        if not ctypes.windll.kernel32.QueryProcessCycleTime(wintypes.HANDLE(int(proc._handle)),
                                                            ctypes.byref(cycles)):
            raise ctypes.WinError()
        rows = {name.decode(): [int(mid), int(tail), int(check)]
                for name, mid, tail, check in re.findall(rb"P2 (\w+) (\d+) (\d+) (\d+)", output)}
        if not rows:
            raise RuntimeError("The test executable contains no P2 profiles")
        return {"cycles": cycles.value, "ns": rows}


def main():
    parser = argparse.ArgumentParser(description="Compare Windows release test executables")
    parser.add_argument("output", type=Path)
    parser.add_argument("binaries", type=Path, nargs="+")
    parser.add_argument("--rounds", type=int, default=9)
    args = parser.parse_args()
    binaries = [p.resolve(strict=True) for p in args.binaries]
    data = {b.stem: [] for b in binaries}
    if len(data) != len(binaries) or args.rounds < 1:
        parser.error("Use distinct file names and positive rounds")
    expected = None
    for i in range(args.rounds + 1):
        for binary in binaries if i % 2 == 0 else binaries[::-1]:
            row = trial(binary)
            checks = {name: values[2] for name, values in row["ns"].items()}
            if expected is not None and checks != expected:
                raise RuntimeError(f"Different checksums {checks} vs {expected}")
            expected = checks
            if i:
                data[binary.stem].append(row)
    args.output.write_text(json.dumps(data, indent=2) + "\n")
    for name in expected:
        print(name, {b: [median(r["ns"][name][i] for r in samples) for i in (0, 1)]
                     for b, samples in data.items()})
    print("cycles", {b: median(r["cycles"] for r in samples) for b, samples in data.items()})


if __name__ == "__main__":
    main()
