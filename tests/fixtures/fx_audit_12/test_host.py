import base64
import os
from pathlib import Path
import struct
import subprocess
import tempfile
import unittest


def encode(value):
    return base64.b64encode(value.encode())


def packet(data):
    return struct.pack("<I", len(data)) + data


class ManagedAttributes(unittest.TestCase):
    def test_restricted_host_commands_and_static_event(self):
        fixture = Path(__file__).resolve().parent
        managed = fixture.parents[2] / "tools" / "managed"
        compiler = Path(os.environ["SystemRoot"]) / "Microsoft.NET/Framework64/v4.0.30319/csc.exe"
        with tempfile.TemporaryDirectory() as directory:
            core = "CitizenFX.Core.Server.dll"
            for source, output in (
                (managed / "Core.cs", core),
                (managed / "Host.cs", "Host.exe"),
                (fixture / "Probe.cs", "Probe.net.dll"),
                (fixture.parent / "managed_denied.cs", "Denied.net.dll"),
                (fixture / "Permissions.cs", "Permissions.net.dll"),
            ):
                options = ["/target:library"] if output.endswith(".dll") else []
                if output != core:
                    options.append("/r:" + core)
                subprocess.run(
                    [compiler, "/nologo", *options, "/out:" + output, source],
                    cwd=directory, check=True, timeout=30,
                )
            root = Path(directory)
            (root / "denied.txt").write_text("private", encoding="utf-8")
            denied = subprocess.run(
                [root / "Host.exe", "demo"], cwd=root,
                input=packet((root / "Denied.net.dll").read_bytes()),
                stdout=subprocess.PIPE, timeout=10,
            )
            self.assertEqual(denied.returncode, 1, denied.stdout)
            self.assertEqual(denied.stdout.strip(), b"ERROR SecurityException")
            permissions = subprocess.run(
                [root / "Host.exe", "demo"], cwd=root,
                input=packet((root / "Permissions.net.dll").read_bytes()),
                stdout=subprocess.PIPE, timeout=10,
            )
            self.assertEqual(permissions.returncode, 0, permissions.stdout)
            self.assertEqual(permissions.stdout.strip(), b"OK " + encode("restricted\n"))
            image = (root / "Probe.net.dll").read_bytes()
            for value in ("one", "two"):
                frames = b",".join(
                    b":" + encode(name) + b":0:" + encode(name + " " + value) + b":" + encode(value)
                    for name in ("open12", "lock12")
                )
                result = subprocess.run(
                    [root / "Host.exe", "demo"], cwd=root,
                    input=packet(image) + packet(b"") * 2 + bytes([2]) + packet(frames),
                    stdout=subprocess.PIPE, timeout=10,
                )
                self.assertEqual(result.returncode, 0, result.stdout)
                lines = result.stdout.splitlines()
                self.assertEqual(len(lines), 4, lines)
                self.assertCountEqual(lines[:2], [
                    b"QUERY command " + encode("0open12"),
                    b"QUERY command " + encode("1lock12"),
                ])
                self.assertEqual(lines[2], b"TICK ")
                self.assertTrue(lines[3].startswith(b"OK "), lines)
                self.assertCountEqual(
                    base64.b64decode(lines[3].split()[1]).decode().splitlines(),
                    [f"open 0 open12 {value}", f"locked {value}", f"event {value}",
                     f"private {value}", f"static12 {value}", "tick12"],
                )


if __name__ == "__main__":
    unittest.main()
