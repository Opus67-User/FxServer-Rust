from http.client import HTTPConnection
from importlib.util import find_spec
from pathlib import Path
import sys
import unittest
from unittest.mock import patch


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


if __name__ == "__main__":
    unittest.main()
