import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


SERVER = Path(__file__).resolve().parents[3] / "target/debug/fxserver-rust.exe"


class JavaScriptSelection(unittest.TestCase):
    def test_literal_and_glob_selection(self):
        node = shutil.which(os.environ.get("NODE_EXECUTABLE", "node"))
        self.assertIsNotNone(node, "Set NODE_EXECUTABLE to a Node runtime with --permission")
        for name in (
            "probe.js", "probe.js.txt", "probe.Js", "probe.jS",
            "probe.JS", "PrObE.js", "probe.Js.txt",
        ):
            for entry in (name, "probe.*"):
                with self.subTest(name=name, entry=entry), tempfile.TemporaryDirectory() as directory:
                    root = Path(directory)
                    resource = root / "resources/probe"
                    resource.mkdir(parents=True)
                    (resource / "fxmanifest.lua").write_text(
                        "fx_version 'cerulean'\ngame 'gta5'\nnode_version '22'\n"
                        f"server_script '{entry}'\nserver_script 'control.js'\n"
                    )
                    (resource / "control.js").write_text("console.log('JS10|CONTROL');")
                    (resource / name).write_text(
                        f"console.log('JS10|{name}|'+typeof process);"
                    )
                    (root / "server.cfg").write_text("ensure probe\n")
                    (root / "server.toml").write_text(
                        f"bind = '127.0.0.1:0'\nnode_executable = '{node}'\n",
                        encoding="utf-8",
                    )
                    result = subprocess.run(
                        [SERVER, "server.toml", "+exec", "server.cfg"],
                        cwd=root,
                        input=b"quit\n",
                        stdout=subprocess.PIPE,
                        stderr=subprocess.STDOUT,
                        timeout=20,
                    )
                    log = result.stdout.decode(errors="replace")
                    unmatched = entry == "probe.*" and name == "PrObE.js"
                    loaded = name == "probe.js" or entry == "PrObE.js"
                    self.assertEqual(result.returncode, 0, log)
                    self.assertEqual(log.count("JS10|CONTROL"), 1, log)
                    self.assertEqual(log.count(f"JS10|{name}|"), int(loaded), log)
                    if loaded:
                        self.assertIn(f"JS10|{name}|object", log)
                    self.assertEqual("no files matched" in log, unmatched, log)


if __name__ == "__main__":
    unittest.main()
