import argparse
import hashlib
import shutil
import subprocess
import tempfile
from pathlib import Path


ROOT = Path(__file__).resolve().parents[2]
CONTROL = ROOT / "tests" / "fixtures" / "component_event"
PAIRS = {
    (
        "c4f3cfa3ee98de87c53a3f0d888f0435ff76ff081b18de95d9bd2b90fd002b22",
        "3d17937edf8eaa4228017867495551b5b22492eedc3668459002c2962dc5107a",
    ): 38781,
    (
        "972c291605d742a720b183be5a708e9e9c56e873e2321b589a5ed595170bff9c",
        "a129b18d41521834ed9b848dc613eae8117f074c8ea0903d141974f859306f91",
    ): 38790,
}


def probe(artifact: Path, work: Path) -> None:
    hashes = []
    for name in ("CoreRT.dll", "citizen-server-instance.dll"):
        copy = shutil.copyfile(artifact / name, work / name)
        hashes.append(hashlib.sha256(copy.read_bytes()).hexdigest())
    build = PAIRS.get(tuple(hashes))
    if build is None:
        raise SystemExit("Expected the original Windows 38781 or 38790 DLL pair")
    print(f"Testing Windows {build}", flush=True)
    subprocess.run(
        [
            "cl.exe", "/nologo", "/EHsc", "/std:c++17", "/MD", "/O2",
            f"/I{ROOT / 'src/components'}", f"/I{ROOT / 'vendor/cfx-event'}",
            "/c", CONTROL / "control.cpp",
        ],
        cwd=work, check=True, timeout=90,
    )
    subprocess.run(
        ["rustc", "--edition=2024", "-C", "link-arg=control.obj", CONTROL / "control.rs",
         "-o", "event-check.exe"],
        cwd=work, check=True, timeout=90,
    )
    subprocess.run([work / "event-check.exe"], cwd=work, check=True, timeout=20)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Test a standalone Cfx event in an x64 MSVC developer shell.")
    parser.add_argument("artifact", type=Path)
    with tempfile.TemporaryDirectory() as directory:
        probe(parser.parse_args().artifact, Path(directory))
