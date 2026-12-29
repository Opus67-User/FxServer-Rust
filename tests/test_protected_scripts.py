import os
import re
import shutil
import socket
import subprocess
import tempfile
import unittest
from pathlib import Path

FIXTURE = Path(__file__).parent / "fixtures/protected_scripts"
BINARY = os.environ.get("FXSERVER_ESCROW_BINARY")
KEY = os.environ.get("CFX_BENCH_LICENSE_KEY")
DICTIONARY = os.environ.get("FX_ONESYNC_DICTIONARY")
NEEDED = "FXSERVER_ESCROW_BINARY, CFX_BENCH_LICENSE_KEY and FX_ONESYNC_DICTIONARY are not set"


@unittest.skipUnless(BINARY and KEY and DICTIONARY, NEEDED)
class ProtectedScripts(unittest.TestCase):
    def test_scripts_in_the_cfx_process_match_the_recorded_stock_output(self):
        with socket.socket() as listener:
            listener.bind(("127.0.0.1", 0))
            port = listener.getsockname()[1]
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for name in ("library", "peer", "trusted"):
                shutil.copytree(FIXTURE / name, root / "resources" / name)
            (root / "server.toml").write_text(
                f"bind = '127.0.0.1:{port}'\nlocal_game = true\nlocal_onesync = true\n"
                f"onesync_dictionary = '{Path(DICTIONARY).as_posix()}'\nescrow_lua_resources = ['trusted']\n",
                encoding="utf-8")
            config = (FIXTURE / "server.cfg").read_text(encoding="utf-8")
            (root / "server.cfg").write_text(f"set test_port {port}\n{config}", encoding="utf-8")
            server = subprocess.run(
                [Path(BINARY).resolve(), "--cfx-escrow", "server.toml", "+exec", "server.cfg"], cwd=root,
                stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=60,
            )
        log = server.stdout.decode("utf-8", errors="replace")
        self.assertNotIn(KEY, log)
        actual = re.findall(r"(?:TRUSTED|PEER)\|.*", log)
        expected = (FIXTURE / "stock.txt").read_text(encoding="utf-8").splitlines()
        self.assertEqual([line.rstrip() for line in actual], expected)


if __name__ == "__main__":
    unittest.main()
