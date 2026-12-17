import contextlib
import io
from pathlib import Path
import tempfile
import unittest

from audit_38781 import LISTENERS, LUA, compare, records


def trace():
    rows = [f"listener|{stage}|null|string|empty" for stage in LISTENERS]
    rows.extend(f"{key}|true|nil|nil|nil" for key in LUA if not key.startswith("manifest"))
    rows.extend(["manifest|table|function", "manifest-call|42|42"])
    return [f"[script:audit] AUDIT38781|{row}^7\x1b[0m" for row in rows]


class AuditTests(unittest.TestCase):
    def test_extracts_only_complete_startup_rows(self):
        log = "\n".join(trace() + ["AUDIT38781|health|1"])
        values = records(log)
        self.assertEqual(len(values), 17)
        self.assertEqual(values["manifest-call"], "42|42")
        self.assertEqual(len(records(log, listeners_only=True)), 6)

    def test_rejects_missing_duplicate_and_truncated_observations(self):
        rows = trace()
        for invalid in [rows[1:], rows[:-1], rows + rows[:1], rows[:-1] + ["AUDIT38781|manifest-call|42"]]:
            with self.assertRaises(ValueError):
                records("\n".join(invalid))

    def test_reports_listener_order_and_value_differences(self):
        rows = trace()
        with tempfile.TemporaryDirectory() as work, contextlib.redirect_stdout(io.StringIO()):
            paths = [Path(work) / name for name in ("reference", "rust")]
            paths[0].write_text("\n".join(rows), encoding="utf-8")
            self.assertEqual(compare(paths[:1] * 2, False), 0)
            for changed in [rows[:2][::-1] + rows[2:], [row.replace("null", "undefined") for row in rows]]:
                paths[1].write_text("\n".join(changed), encoding="utf-8")
                self.assertEqual(compare(paths, True), 1)
