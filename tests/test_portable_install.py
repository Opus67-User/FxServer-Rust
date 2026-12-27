from http.client import HTTPConnection
from importlib.util import find_spec
import os
from pathlib import Path
import sys
import tempfile
import time
import unittest
from unittest.mock import Mock, patch


LOG = """
  FXSERVER  /  [..] Dashboard worker limit 2
  FXSERVER  /  [>>] Node.js attempt=1 written_bytes=100 offset=0 elapsed_ms=74
  FXSERVER  /  [>>] Node.js attempt=2 written_bytes=200 offset=100 elapsed_ms=62
  FXSERVER  /  [OK] Download Node.js  1.1400s
  FXSERVER  /  [>>] Verify downloaded Node.js  300 bytes  100%  0.01 MiB/s  0.0210s
  FXSERVER  /  [OK] Node.js runtime  1.1620s
  FXSERVER  /  [OK] OneSync dictionary  0.0171s
  FXSERVER  /  [OK] Dashboard resources  0.2150s
  FXSERVER  /  [OK] Game host  0.1340s
  FXSERVER  /  [OK] Setup complete in 1.55s  |  Starting txAdmin...
"""


def prepare_catalog(server):
    from resource_performance import MANIFEST

    manifest = MANIFEST + "server_only 'yes'\nserver_scripts {'first.lua', 'last.lua'}\n"
    for i in range(512):
        folder = server / "resources" / f"probe{i:03}"
        folder.mkdir(parents=True)
        (folder / "fxmanifest.lua").write_text(manifest, encoding="utf-8")
    probe = server / "resources/probe000"
    (probe / "first.lua").write_text("seen = (seen or 0) + 1", encoding="utf-8")
    (probe / "last.lua").write_text("""
assert(seen == 1 and GetNumResources() >= 512)
assert(GetNumResourceMetadata('probe511', 'server_script') == 2)
assert(GetResourceMetadata('probe511', 'server_script', 0) == 'first.lua')
assert(GetResourceMetadata('probe511', 'server_script', 1) == 'last.lua')
SetResourceKvpIntNoSync('p_b', 1)
SetResourceKvpIntNoSync('p_a', 2)
local old = StartFindKvp('p_')
SetResourceKvpIntNoSync('p_b', 3)
assert(GetResourceKvpInt('p_b') == 3)
local same = StartFindKvp('p_')
DeleteResourceKvpNoSync('p_a')
local current = StartFindKvp('p_')
for _, handle in ipairs({old, same}) do
    assert(FindKvp(handle) == 'p_a' and FindKvp(handle) == 'p_b' and FindKvp(handle) == nil)
    EndFindKvp(handle)
end
assert(FindKvp(current) == 'p_b' and FindKvp(current) == nil)
EndFindKvp(current)
assert(SaveResourceFile(GetCurrentResourceName(), 'verified.txt', 'ok', 2) == 1)
""", encoding="utf-8")
    with (server / "server.cfg").open("a", encoding="utf-8") as config:
        config.write("ensure probe000\n")
    return probe / "verified.txt"


@unittest.skipUnless(find_spec("psutil") and find_spec("bcrypt"), "requires psutil and bcrypt")
class PortableInstallTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        directory = Path(__file__).resolve().parents[1] / "tools/benchmarks"
        with patch.object(sys, "path", [str(directory), *sys.path]):
            import portable_install
        cls.benchmark = portable_install

    def test_resume_keeps_offsets_separate_from_writes_and_verification(self):
        row = self.benchmark.parse_setup(LOG, 2)
        self.assertEqual(row["setup_ms"], 1550)
        self.assertEqual(row["retries"], 1)
        self.assertEqual(row["downloads"]["Node.js"], [
            dict(written_bytes=100, offset=0, elapsed_ms=74),
            dict(written_bytes=200, offset=100, elapsed_ms=62),
        ])
        self.assertEqual(row["phases_ms"]["Verify downloaded Node.js"], 21)
        self.assertEqual(row["phases_ms"]["Download Node.js"], 1140)

    def test_incomplete_or_mislabelled_trials_are_rejected(self):
        for text in (LOG.replace("limit 2", "limit 3"), LOG.replace("attempt=2", "attempt=3"),
                     LOG.replace("attempt=", "missing="),
                     LOG.replace("Download Node.js", "Download other"), LOG.replace("[OK]", "[FAIL]", 1),
                     LOG.replace("Game host", "Unknown"), LOG.replace("Setup complete", "Incomplete")):
            with self.subTest(log=text), self.assertRaises(ValueError):
                self.benchmark.parse_setup(text, 2)

    def test_peaks_use_elapsed_time_and_distinguish_disk_and_tls(self):
        samples = [(1, 0, 0, 0, 0), (1.25, 0.5, 0, 2**20, 2**19), (1.75, 0.75, 2**20, 2**20, 2**21)]
        peaks = self.benchmark.peaks(samples, True)
        self.assertEqual(peaks, dict(launcher_cpu_pct=200, disk_read_mib_s=2, disk_write_mib_s=4, tls_mib_s=3))
        self.assertNotIn("tls_mib_s", self.benchmark.peaks(samples, None))

    def test_download_tunnel_rejects_other_hosts_and_ports(self):
        with self.benchmark.download_link(8) as link:
            for destination in ("127.0.0.1:443", "nodejs.org:80", "nodejs.org.example.org:443"):
                with self.subTest(destination=destination):
                    client = HTTPConnection("127.0.0.1", link.server_port, timeout=2)
                    try:
                        client.request("CONNECT", destination)
                        self.assertEqual(client.getresponse().status, 403)
                    finally:
                        client.close()
            self.assertEqual(link.received, 0)

    def test_restarts_alternate_existing_installations_after_comparing_assets(self):
        expected = dict(txadmin="8.1.3", assets=dict(files=69, sha256="identical"), downloads={})
        with (
            patch.object(self.benchmark, "profile"),
            patch.object(self.benchmark, "launch", return_value=expected) as launch,
        ):
            runs = list(self.benchmark.compare_restarts(Path("old"), Path("new"), 2))
        self.assertEqual([(i, label) for i, label, _ in runs], [
            (0, "baseline"), (0, "current"), (1, "baseline"), (1, "current"), (2, "current"), (2, "baseline"),
        ])
        for i, call in enumerate(launch.call_args_list):
            self.assertTrue(call.kwargs["verbose"])
            self.assertEqual(call.kwargs.get("check_files", False), i < 2)
            if i >= 2:
                self.assertEqual(call.args[1], call.args[0] / "FXServer.exe")

    def test_readiness_ignores_a_loopback_connection_to_its_own_source_port(self):
        process = Mock()
        process.poll.return_value = None
        endpoint = ("127.0.0.1", 50123)
        with patch("txadmin_startup.HTTPConnection") as factory:
            conn = factory.return_value
            conn.sock.getpeername.return_value = endpoint
            conn.sock.getsockname.side_effect = [endpoint, ("127.0.0.1", 50124)]
            conn.getresponse.return_value.status = 200
            conn.getresponse.return_value.read.return_value = b"ready"
            _, body = self.benchmark.wait_for(process, time.monotonic(), endpoint[1], "/")
        self.assertEqual(body, b"ready")
        self.assertEqual(conn.close.call_count, 2)
        conn.request.assert_called_once_with("GET", "/")

    @unittest.skipUnless(os.environ.get("FXSERVER_RUST_BIN"), "Set FXSERVER_RUST_BIN to a built server executable")
    def test_large_catalog_checks_script_order_and_kvp_on_the_game_host(self):
        directory = Path(__file__).resolve().parents[1] / "tools/benchmarks"
        binary = Path(os.environ["FXSERVER_RUST_BIN"]).resolve(strict=True)
        with tempfile.TemporaryDirectory() as work, patch.object(sys, "path", [str(directory), *sys.path]):
            from resource_performance import running

            root = Path(work)
            marker = prepare_catalog(root)
            self.assertFalse(marker.exists())
            with running(binary, root, ["probe000"], "lists", workdir=root, exec_cfg="server.cfg", discovered=512):
                self.assertEqual(marker.read_bytes(), b"ok")

    def test_restarts_reject_different_assets_or_repeated_downloads(self):
        good = dict(txadmin="8.1.3", assets=dict(files=69, sha256="identical"), downloads={})
        for rows in ([good, dict(good, assets={"files": 69, "sha256": "different"})],
                     [good, good, dict(good, downloads={"Node.js": [{}]})]):
            with (
                self.subTest(count=len(rows)),
                patch.object(self.benchmark, "profile"),
                patch.object(self.benchmark, "launch", side_effect=rows),
                self.assertRaises(ValueError),
            ):
                list(self.benchmark.compare_restarts(Path("old"), Path("new"), 1))


if __name__ == "__main__":
    unittest.main()
