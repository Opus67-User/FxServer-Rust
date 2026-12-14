import unittest

from tools.onesync.onesync_scope import parse_trace, summarize


def trace():
    def row(stage, time, owner, x, car=197):
        return (f"[script:audit] SCOPE|{stage}|{time}|2|1|{owner}|2|0|"
                f"{car},-936,40|{x},-936,40|195,-936,33|end^7")

    return "\n".join([
        "AUDIT|primary",
        row("before", 1100, 2, 217),
        row("tick", 1200, 2, 850),
        row("crossed", 1400, 2, 900),
        row("tick", 1500, 1, 900, 200),
        row("tick", 1600, 1, 900),
        row("after", 4900, 2, 900),
    ])


class ScopeTests(unittest.TestCase):
    def test_transient_owner_and_displacement(self):
        lines = list(summarize(parse_trace(trace())))
        self.assertEqual(len(lines), 5)
        self.assertIn("-300 ms before owner=2", lines[0])
        self.assertIn("+0 ms crossed owner=2", lines[1])
        self.assertIn("+100 ms tick owner=1", lines[2])
        self.assertIn("+3500 ms after owner=2", lines[3])
        self.assertIn("displacement=3.00, max gap=3300 ms", lines[4])

    def test_rejects_incomplete_or_combined_logs(self):
        for log in ["", trace().rsplit("\n", 1)[0], trace() + "\n" + trace()]:
            with self.subTest(log=log), self.assertRaises(ValueError):
                parse_trace(log)

    def test_rejects_uncontrolled_runs(self):
        for old, new in [
            ("|4900|", "|4899|"),
            ("|1500|", "|1400|"),
            ("|850,", "|851,"),
            ("|2|0|", "|3|0|"),
            ("|2|0|", "|2|13|"),
            ("|200,", "|nan,"),
            ("|end", ""),
            ("|2|1|2|", "|2|1|1|"),
            ("|900,", "|500,"),
        ]:
            with self.subTest(new=new), self.assertRaises(ValueError):
                parse_trace(trace().replace(old, new, 1))
