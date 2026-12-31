import os
import re
import shutil
import subprocess
import tempfile
import time
import unittest
from pathlib import Path

FIXTURE = Path(__file__).parent / "fixtures/csharp"
BINARY = os.environ.get("FXSERVER_CSHARP_BINARY")
RESOURCES = ("lua_peer", "csharp_b", "csharp_a")


@unittest.skipUnless(BINARY, "FXSERVER_CSHARP_BINARY is not set")
class CSharpResources(unittest.TestCase):
    def test_matches_the_recorded_stock_output(self):
        binary = Path(BINARY).resolve()
        if os.name == "nt":
            libraries = binary.parent / "citizen/clr2/lib/mono/4.5/ref"
            compiler = Path(os.environ["SystemRoot"]) / "Microsoft.NET/Framework64/v4.0.30319/csc.exe"
        else:
            libraries = binary.parent / "cfx/citizen/clr2/lib/mono/4.5"
            compiler = Path(shutil.which("mcs"))
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for name in RESOURCES:
                shutil.copytree(FIXTURE / name, root / "resources" / name)
            assembly = root / "resources/csharp_a/Probe.net.dll"
            subprocess.run(
                [compiler, "-nologo", "-target:library", "-r:Microsoft.CSharp.dll",
                 *(f"-r:{file}" for file in sorted(libraries.glob("CitizenFX.Core*.dll"))),
                 f"-out:{assembly}", FIXTURE / "Probe.cs"],
                check=True, timeout=30,
            )
            shutil.copy(assembly, root / "resources/csharp_b")
            (root / "server.toml").write_text(
                "bind = '127.0.0.1:0'\nlocal_game = true\n", encoding="utf-8")
            grants = "".join(f"add_unsafe_csharp_permission {name}\n" for name in RESOURCES[1:])
            ensures = "".join(f"ensure {name}\n" for name in RESOURCES)
            (root / "server.cfg").write_text(
                (FIXTURE / "server.cfg").read_text(encoding="utf-8") + grants + ensures, encoding="utf-8")
            log = root / "server.log"
            with log.open("wb") as output:
                server = subprocess.Popen(
                    [binary, "server.toml", "+exec", "server.cfg"], cwd=root,
                    stdin=subprocess.PIPE, stdout=output, stderr=subprocess.STDOUT,
                )
                try:
                    limit = time.monotonic() + 30
                    while time.monotonic() < limit and server.poll() is None:
                        text = log.read_text(encoding="utf-8", errors="replace")
                        if "csharp_a|done" in text and "lua|done" in text:
                            break
                        time.sleep(0.2)
                    server.communicate(b"quit\n", timeout=10)
                finally:
                    server.kill()
                    server.wait()
            actual = re.findall(r"CHECK\|.*", log.read_text(encoding="utf-8", errors="replace"))
        expected = (FIXTURE / "stock.txt").read_text(encoding="utf-8").splitlines()
        self.assertCountEqual(map(str.strip, actual), expected)


if __name__ == "__main__":
    unittest.main()
