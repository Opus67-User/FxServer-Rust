import argparse
import hashlib
import os
from pathlib import Path
import struct
import subprocess
import tempfile


PACKAGE_SHA256 = "17fd82b06b6ca68b18891a22840d09c03628b353914c4e9ffdb6f62383f0ad81"
EXPECTED_ERROR = (
    b"ERROR VerificationException in "
    b"vMenu.Enhanced.Data.Permissions.PermissionCategoryAttribute.set_Prefix"
)


def verified_images(server):
    images = {}
    digest = hashlib.sha256()
    for path in sorted(server.glob("*.dll"), key=lambda file: file.name):
        if path.is_symlink() or not path.is_file():
            raise SystemExit("Expected regular DLL files")
        image = path.read_bytes()
        digest.update(path.name.encode() + b"\0" + hashlib.sha256(image).digest())
        images[path.name] = image
    if digest.hexdigest() != PACKAGE_SHA256:
        raise SystemExit("DLL set differs from Legacy 1.0.22, host was not started")
    return images


def probe(images, base):
    compiler = Path(os.environ["SystemRoot"]) / r"Microsoft.NET\Framework64\v4.0.30319\csc.exe"
    source = Path(__file__).resolve().parent
    core = base / "CitizenFX.Core.Server.dll"
    host = base / "Host.exe"
    main = images.pop("vMenu.Legacy.Core.Server.net.dll")
    lib = base / "lib"
    lib.mkdir()
    for name, image in images.items():
        (lib / name).write_bytes(image)
    subprocess.run(
        [compiler, "/nologo", "/target:library", f"/out:{core}", source / "Core.cs"],
        cwd=base, check=True, timeout=30,
    )
    subprocess.run(
        [compiler, "/nologo", f"/r:{core}", f"/out:{host}", source / "Host.cs"],
        cwd=base, check=True, timeout=30,
    )
    data = struct.pack("<i", len(main)) + main + struct.pack("<iB", -1, 1)
    return subprocess.run(
        [host, "vMenu.Enhanced", base], cwd=base, input=data, capture_output=True,
        env={"SystemRoot": os.environ["SystemRoot"]}, timeout=15,
    )


def main():
    parser = argparse.ArgumentParser(
        description="Reproduce the known Legacy 1.0.22 first-tick failure on Windows."
    )
    parser.add_argument("server", type=Path, help="Trusted package server directory")
    args = parser.parse_args()
    images = verified_images(args.server)
    print(f"Verified {len(images)} DLLs")
    with tempfile.TemporaryDirectory() as work:
        result = probe(images, Path(work))
    lines = result.stdout.splitlines()
    if (
        result.returncode != 1
        or len(lines) != 3
        or lines[0] != b"CONVAR s Z2FtZW5hbWU="
        or not lines[1].startswith(b"TICK ")
        or lines[2] != EXPECTED_ERROR
    ):
        raise SystemExit(f"Unexpected host response (exit {result.returncode}): {lines!r}")
    print("Reproduced known failure on tick 1:", EXPECTED_ERROR.decode())


if __name__ == "__main__":
    main()
