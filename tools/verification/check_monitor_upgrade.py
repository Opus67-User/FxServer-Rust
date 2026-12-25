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

        check_edits(monitor, setup)
        shutil.rmtree(runtime / "rust-resources")
        source = runtime / "citizen" / "system_resources" / "monitor"
        client = Path("resource/menu/client/cl_main_page.lua")
        append(source / client)
        expect_warning(setup(), "menu files")
        if (monitor / client).read_bytes() != (source / client).read_bytes():
            raise RuntimeError("Setup did not install the edited menu file")
        print("Edited files survive repeated setup and reinstall with a warning")


def append(path):
    path.write_bytes(path.read_bytes() + b"\n-- edited \xff\n")


def expect_warning(result, name):
    output = result.stdout.decode(errors="replace")
    if result.returncode or "Monitor resource was edited!" not in output or name not in output:
        raise RuntimeError(f"Expected an edit warning for {name}: {output}{result.stderr!r}")


def check_edits(monitor, setup):
    clean = setup()
    if clean.returncode or b"was edited" in clean.stdout:
        raise RuntimeError("Unexpected warning for original files")
    for name, label in [
        ("server.lua", "server.lua"),
        ("menu.lua", "menu.lua"),
        ("webpipe.lua", "webpipe.lua"),
        ("resource/cl_main.lua", "client files"),
        ("resource/menu/server/sv_spectate.lua", "menu files"),
        ("nui/dashboard/panel/manifest.json", "panel files"),
        ("fxmanifest.lua", "fxmanifest.lua"),
    ]:
        path = monitor / name
        append(path)
        before = snapshot(path)
        expect_warning(setup(), label)
        if snapshot(path) != before:
            raise RuntimeError(f"Setup replaced the edited {name}")
    (monitor / "nui/sounds/message.mp3").unlink()
    (monitor / "custom.lua").write_text("return")
    expect_warning(setup(), "client files")
    if not (monitor / "custom.lua").exists():
        raise RuntimeError("Setup removed an added file")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("package", type=Path)
    parser.add_argument("system_resources", type=Path)
    args = parser.parse_args()
    if os.name != "nt":
        parser.error("This test requires Windows file sharing semantics")
    check(args.package, args.system_resources)
