from pathlib import Path
import tempfile
import unittest

from tools.onesync.onesync_control import FIXTURES, check_loss, compare


class ControlLogTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.log = Path(temporary.name) / "probe.log"
        reference = FIXTURES / "onesync_control_live" / "stock-38781.txt"
        self.rows = reference.read_text(encoding="utf-8").splitlines()

    def compare_rows(self, mode, rows):
        log = "\n".join(f"[ script:fixture] ^2{row}^7" for row in rows)
        self.log.write_text(log, encoding="utf-8")
        return compare(self.log, mode)

    def test_scope_and_record_counts_depend_on_mode(self):
        self.assertEqual(self.compare_rows("big", self.rows), (71, []))
        legacy = [row for row in self.rows if not row.startswith("LIVE|player")]
        self.assertEqual(self.compare_rows("legacy", legacy), (65, []))
        self.assertTrue(self.compare_rows("big", legacy)[1])
        self.assertTrue(self.compare_rows("legacy", self.rows)[1])

    def test_ignores_interleaving_between_players_but_preserves_each_sequence(self):
        scope = [i for i, row in enumerate(self.rows) if row.startswith("LIVE|player")]
        a, b = scope[:2]
        self.rows[a], self.rows[b] = self.rows[b], self.rows[a]
        self.assertEqual(self.compare_rows("big", self.rows), (71, []))
        c = next(i for i in scope[2:4] if self.rows[i].split("|")[2:] == self.rows[a].split("|")[2:])
        self.rows[c], self.rows[a] = self.rows[a], self.rows[c]
        self.assertTrue(self.compare_rows("big", self.rows)[1])

    def test_rejects_missed_steps_duplicates_and_wrong_owners(self):
        self.assertTrue(self.compare_rows("big", self.rows[:-1])[1])
        self.assertTrue(self.compare_rows("big", self.rows + [self.rows[1]])[1])
        changed = [row.replace("1/-1", "2/-1") for row in self.rows]
        self.assertTrue(self.compare_rows("big", changed)[1])

    def test_loss_requires_the_right_mode_peer_and_replacement_payload(self):
        rows = ["WIRE 1 32 mode arq"]
        for frame, kind in enumerate(("create", "sync", "remove"), start=10):
            rows.append(f"WIRE 2 32 drop {kind} 4 {frame} 1 0 12")
            rows.append(f"WIRE 3 32 sent {kind} 4 {frame + 1} 1 0 12")
        capture = chr(10).join(rows)
        self.log.write_text(capture, encoding="utf-8")
        check_loss(self.log, "arq")
        for invalid in (capture.replace("arq", "nak"), capture.replace("32 sent", "33 sent"),
                        capture.replace("sent sync 4 12 1 0 12", "sent sync 4 12 1 0 0"),
                        capture.split("WIRE 3 32 sent remove")[0]):
            self.log.write_text(invalid, encoding="utf-8")
            with self.assertRaises(ValueError):
                check_loss(self.log, "arq")

    def test_handoff_requires_both_replies_before_and_after_the_barrier(self):
        rows = (FIXTURES / "onesync_handoff_live" / "stock-38781.txt").read_text().splitlines()
        for seq in range(1, 33):
            step = (seq + 1) // 2
            owner = 2 - step % 2
            for peer in (1, 2):
                state = f"{int(peer == owner)}/{owner}"
                rows.append(f"TRACE|sample|{step}|{seq}|100|{peer}|90|{step}|{state}|{222 - owner * 10}|{owner}")
        self.assertEqual(self.compare_rows("handoff", rows), (16, []))
        self.assertTrue(self.compare_rows("handoff", rows[:-1])[1])
        rows[-1] = rows[-1].replace("|16|1/2|", "|17|1/2|")
        self.assertTrue(self.compare_rows("handoff", rows)[1])

    def test_lifetimes_require_console_counts_and_returned_control(self):
        path = FIXTURES / "audit_onesync" / "lifetimes-stock-38781.txt"
        rows = path.read_text().splitlines()
        self.assertEqual(self.compare_rows("lifetimes", rows), (25, []))
        self.assertTrue(self.compare_rows("lifetimes-big", rows)[1])
        big = path.with_name("lifetimes-big-stock-38781.txt").read_text().splitlines()
        self.assertEqual(self.compare_rows("lifetimes-big", big), (25, []))
        for marker in ("GLOBAL: 8/64", "OBS|return|3|1|1", "AUDIT|done"):
            reduced = [row for row in rows if not row.startswith(marker)]
            self.assertTrue(self.compare_rows("lifetimes", reduced)[1])

    def test_lifecycle_and_hash_fixtures(self):
        for folder, mode, count in (("native_bridge_entities", "hashes", 11), ("onesync_removal", "removal", 6), ("onesync_attach_live", "attachment", 18)):
            self.assertEqual(compare(FIXTURES / folder / "stock-38781.txt", mode), (count, []))


if __name__ == "__main__":
    unittest.main()
