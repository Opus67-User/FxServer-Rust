import unittest

from tools.onesync.onesync_delivery import FIXTURES, verify


def baseline(fixture):
    path = FIXTURES / fixture / "live_expected.log"
    return path.read_text(encoding="utf-8").splitlines()


class DeliveryTests(unittest.TestCase):
    def test_accepts_network_acknowledgments_in_either_order(self):
        rows = baseline("onesync_network_events")
        rows[-1], rows[-2] = rows[-2], rows[-1]
        rows.extend([
            "NETWORK-PROBE|rate-disconnect|Reliable network event overflow.",
            "NETWORK-PROBE|rate-accepted|200",
        ])
        self.assertEqual(verify("network-default", ("[script] " + row for row in rows)), (12, 2))

    def test_rejects_lost_callbacks_and_duplicate_results(self):
        rows = baseline("onesync_network_events")
        drop = "NETWORK-PROBE|rate-disconnect|Reliable network event overflow."
        with self.assertRaises(ValueError):
            verify("network-default", rows + [drop, "NETWORK-PROBE|rate-accepted|128"])
        with self.assertRaises(ValueError):
            verify("network-soft", rows + [rows[-1], "NETWORK-PROBE|rate-accepted|10"])

    def test_rejects_unexpected_disconnect_after_soft_limit(self):
        rows = baseline("onesync_network_events") + ["NETWORK-PROBE|rate-accepted|10"]
        self.assertEqual(verify("network-soft", rows), (12, 1))
        shutdown = "NETWORK-PROBE|rate-disconnect|Server shutting down: Quit command executed."
        for reason in (shutdown, "NETWORK-PROBE|rate-disconnect|Exiting"):
            self.assertEqual(verify("network-soft", rows + [reason]), (12, 1))
        with self.assertRaises(ValueError):
            verify("network-soft", rows + ["NETWORK-PROBE|rate-disconnect|overflow"])

    def test_rejects_empty_soft_burst_before_shutdown(self):
        rows = baseline("onesync_network_events")
        rows.extend([
            "NETWORK-PROBE|rate-accepted|0",
            "NETWORK-PROBE|rate-disconnect|Server shutting down: Quit command executed.",
        ])
        with self.assertRaisesRegex(ValueError, "rate-accepted.*0"):
            verify("network-soft", rows)

    def test_fixed_slot_join_snapshot_and_startup_rate(self):
        rows = baseline("onesync_bag_scope")
        self.assertEqual(verify("state-fixed", rows + ["OBS|count|10"]), (3, 1))
        with self.assertRaises(ValueError):
            verify("state-fixed", rows + ["OBS|count|100"])
        with self.assertRaises(ValueError):
            verify("state-fixed", rows[:2] + ["OBS|observer|visible|nil|nil", "OBS|count|10"])

    def test_preserves_state_bag_callback_order_and_input_count(self):
        rows = baseline("onesync-state-bags")
        result = "STATE-BAG-PROBE|rate-accepted|100|100"
        self.assertEqual(verify("state-soft", rows + [result]), (19, 1))
        with self.assertRaises(ValueError):
            verify("state-soft", rows + ["STATE-BAG-PROBE|rate-accepted|10|10"])
        with self.assertRaises(ValueError):
            verify("state-soft", rows + ["STATE-BAG-PROBE|rate-accepted|100|10"])
        rows[1], rows[2] = rows[2], rows[1]
        with self.assertRaises(ValueError):
            verify("state-soft", rows + [result])
