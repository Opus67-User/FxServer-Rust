import os
import re
import shutil
import socket
import subprocess
import tempfile
import unittest
from pathlib import Path

FIXTURES = Path(__file__).parent / "fixtures"
BINARY = os.environ.get("FXSERVER_ESCROW_BINARY")
KEY = os.environ.get("CFX_BENCH_LICENSE_KEY")
DICTIONARY = os.environ.get("FX_ONESYNC_DICTIONARY")
NEEDED = "FXSERVER_ESCROW_BINARY, CFX_BENCH_LICENSE_KEY and FX_ONESYNC_DICTIONARY are not set"


@unittest.skipUnless(BINARY and KEY and DICTIONARY, NEEDED)
class ProtectedScripts(unittest.TestCase):
    def check(self, fixture, resources, lines, prepare=None):
        with socket.socket() as listener:
            listener.bind(("127.0.0.1", 0))
            port = listener.getsockname()[1]
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for name in resources:
                shutil.copytree(fixture / name, root / "resources" / name)
            if prepare:
                prepare(root / "resources")
            (root / "server.toml").write_text(
                f"bind = '127.0.0.1:{port}'\nlocal_game = true\nlocal_onesync = true\n"
                f"onesync_dictionary = '{Path(DICTIONARY).as_posix()}'\nescrow_lua_resources = ['trusted']\n",
                encoding="utf-8")
            config = (fixture / "server.cfg").read_text(encoding="utf-8")
            (root / "server.cfg").write_text(f"set test_port {port}\n{config}", encoding="utf-8")
            server = subprocess.run(
                [Path(BINARY).resolve(), "--cfx-escrow", "server.toml", "+exec", "server.cfg"], cwd=root,
                stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=60,
            )
        log = server.stdout.decode("utf-8", errors="replace")
        self.assertNotIn(KEY, log)
        expected = (fixture / "stock.txt").read_text(encoding="utf-8").splitlines()
        self.assertEqual([line.rstrip() for line in re.findall(lines, log)], expected)

    def test_scripts_in_the_cfx_process_match_the_recorded_stock_output(self):
        self.check(FIXTURES / "protected_scripts", ("library", "peer", "trusted"), r"(?:TRUSTED|PEER)\|.*")

    @unittest.skipUnless(os.name == "nt", "compiles C# with the Windows compiler")
    def test_callbacks_reach_csharp_and_come_back(self):
        fixture = FIXTURES / "protected_callbacks"
        libraries = Path(BINARY).resolve().parent / "citizen/clr2/lib/mono/4.5"

        def compile_peer(resources):
            subprocess.run(
                [Path(os.environ["SystemRoot"]) / "Microsoft.NET/Framework64/v4.0.30319/csc.exe",
                 "-nologo", "-target:library", "-r:Microsoft.CSharp.dll", f"-r:{libraries / 'CitizenFX.Core.dll'}",
                 f"-out:{resources / 'cspeer/Peer.net.dll'}", fixture / "Peer.cs"],
                check=True, timeout=30,
            )
        self.check(fixture, ("cspeer", "trusted"), r"CB\|.*", compile_peer)


if __name__ == "__main__":
    unittest.main()
