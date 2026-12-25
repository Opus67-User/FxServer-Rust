import argparse
import os
from pathlib import Path
import shutil
import subprocess
import tempfile


ROOT = Path(__file__).resolve().parents[2]
SCRIPTS = [
    ("menu.lua", "cc4651438", "menu-before-latent.lua"),
    ("menu.lua", "6ee1fdb9a", "menu-before-join-lookup.lua"),
    ("menu.lua", "3c875ca7d", "menu-before-live-status.lua"),
    ("server.lua", "c96d8527b", "monitor-before-beta4.lua"),
]


def snapshot(path):
    stat = path.stat()
    return path.read_bytes(), stat.st_mtime_ns, stat.st_ino


def check(package, resources):
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        runtime = root / "txRuntime"
        monitor = runtime / "rust-resources" / "monitor"
        for name in ("portable-setup.exe", "fxserver-rust.exe", "vcruntime140.dll"):
            if name != "vcruntime140.dll" or (package / name).exists():
                shutil.copyfile(package / name, root / name)
        for name in ("chat", "monitor"):
            shutil.copytree(resources / name, runtime / "citizen" / "system_resources" / name)

        def setup():
            return subprocess.run(
                [root / "portable-setup.exe", "dashboard-resources"],
                cwd=root, capture_output=True, timeout=60,
            )

        setup().check_returncode()
        tracked = []
        for name, revision, backup_name in SCRIPTS:
            path = monitor / name
            backup = runtime / backup_name
            original = subprocess.check_output(
                ["git", "show", f"{revision}:tools/portable/monitor/{name}"], cwd=ROOT
            )
            path.write_bytes(original)
            before = snapshot(path)
            with path.open("rb"):
                result = setup()
            if not result.returncode or snapshot(path) != before or backup.read_bytes() != original:
                raise RuntimeError(f"Expected interruption after backing up {name}")
            saved = snapshot(backup)
            setup().check_returncode()
            expected = (ROOT / "tools" / "portable" / "monitor" / name).read_bytes()
            if path.read_bytes().replace(b"\r\n", b"\n") != expected.replace(b"\r\n", b"\n"):
                raise RuntimeError(f"Unexpected replacement for {name}")
            if snapshot(backup) != saved:
                raise RuntimeError(f"Replaced backup for {name}")
            tracked.extend([path, backup])
            stable = list(map(snapshot, tracked))
            setup().check_returncode()
            if list(map(snapshot, tracked)) != stable:
                raise RuntimeError(f"Repeated setup changed files after upgrading {name}")
            print(f"{name} at {revision} interruption, recovery and repeat passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("package", type=Path)
    parser.add_argument("system_resources", type=Path)
    args = parser.parse_args()
    if os.name != "nt":
        parser.error("This test requires Windows file sharing semantics")
    check(args.package, args.system_resources)
