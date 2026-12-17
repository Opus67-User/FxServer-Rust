import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


def verify(binary, root):
    env = {k: v for k, v in os.environ.items() if k.upper() in {
        "WINDIR", "SYSTEMROOT", "SYSTEMDRIVE", "USERPROFILE", "APPDATA",
        "LOCALAPPDATA", "PROGRAMFILES", "PROGRAMDATA",
    }}
    env.update(TEMP=str(root), TMP=str(root))
    launcher = root / "FXServer.exe"
    shutil.copyfile(binary, launcher)
    child = root / "escrowRuntime/fxserver-rust.exe"
    for attempt in range(2):
        result = subprocess.run(
            [launcher, "--escrow"], cwd=root, env=env, input=b"", capture_output=True,
            creationflags=subprocess.CREATE_NO_WINDOW, timeout=360,
        )
        if not result.returncode or b"expected a private sv_licenseKey" not in result.stderr:
            raise RuntimeError("The launcher did not reach the missing-key check")
        if attempt and b"Downloading" in result.stdout:
            raise RuntimeError("Unexpected second download")
        with tempfile.TemporaryDirectory(dir=root) as scratch:
            worker = subprocess.run(
                [child, "--cfx-escrow-worker"], cwd=scratch, env=env, input=b"",
                capture_output=True, creationflags=subprocess.CREATE_NO_WINDOW, timeout=120,
            )
        if worker.stdout != (5).to_bytes(4, "little") + b"38790":
            raise RuntimeError("The packaged resource worker did not report readiness for 38790")
        if not attempt:
            shutil.copyfile(launcher, child)
    print("PASS fresh Escrow bootstrap and repair of a stale launcher copy without a key")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Exercise the published single-file Windows launcher")
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    if sys.platform != "win32":
        parser.error("Use Windows 11 x64")
    with tempfile.TemporaryDirectory(prefix="Escrow bootstrap ") as folder:
        verify(args.binary.resolve(strict=True), Path(folder))
