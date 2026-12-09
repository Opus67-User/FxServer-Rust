import unittest

from tools import native_parity


def complete_log(overrides=None, omitted=()):
    values = dict.fromkeys(native_parity.CASE_IDS, "integer 1")
    values.update(overrides or {})
    lines = [
        f"\x1b[90m[script:native_parity]\x1b[0m [native-parity] value {case} {value}^7"
        for case, value in sorted(values.items())
        if case not in omitted
    ]
    lines.extend(f"[native-parity] passed {group}" for group in sorted(native_parity.PASS_GROUPS))
    return "\n".join(lines)


class NativeParityComparatorTests(unittest.TestCase):
    def test_matches_complete_logs_and_ignores_console_prefixes(self):
        data = complete_log({"runtime.game_name": "string 0x6678736572766572"})
        expected = native_parity.parse_trace(data, "stock")
        actual = native_parity.parse_trace(data, "rust")
        self.assertEqual(list(native_parity.compare(expected, actual)), [])

    def test_rejects_equally_incomplete_captures(self):
        data = complete_log(omitted=["resource.index_zero"]).rsplit("\n", 1)[0]
        trace = native_parity.parse_trace(data, "capture")
        failures = list(native_parity.compare(trace, trace))
        self.assertEqual(len(failures), 4)
        self.assertTrue(any("missing scenario resource.index_zero" in line for line in failures))
        self.assertTrue(any("missing completion group" in line for line in failures))

    def test_rejects_duplicate_and_malformed_records(self):
        cases = (
            ("value hash.nul integer 1", "duplicate scenario"),
            ("value unknown.case integer 1", "unknown scenario"),
            ("passed GetNumResources, GetResourceByFindIndex", "duplicate completion group"),
        )
        for record, reason in cases:
            with self.subTest(record=record), self.assertRaisesRegex(ValueError, reason):
                native_parity.parse_trace(f"{complete_log()}\n[native-parity] {record}", "capture")
        with self.assertRaisesRegex(ValueError, "malformed value"):
            native_parity.parse_trace("[native-parity] value hash.nul integer 1^72", "capture")

    def test_compares_lua_types_and_values(self):
        stock = native_parity.parse_trace(complete_log(), "stock")
        rust = native_parity.parse_trace(
            complete_log({"hash.nul": "integer -17", "convar.true_default": "boolean true"}),
            "rust",
        )
        self.assertEqual(
            list(native_parity.compare(stock, rust)),
            [
                "convar.true_default: stock integer 1, Rust boolean true",
                "hash.nul: stock integer 1, Rust integer -17",
            ],
        )

    def test_distinguishes_signed_zero_and_accepts_nonfinite_float_results(self):
        values = {
            "convar.float_nan": "float nan",
            "convar.float_infinity": "float -inf",
            "convar.float_hex_negative_zero": "float -0.0",
        }
        stock = native_parity.parse_trace(complete_log(values), "stock")
        values["convar.float_hex_negative_zero"] = "float 0.0"
        rust = native_parity.parse_trace(complete_log(values), "rust")
        self.assertEqual(
            list(native_parity.compare(stock, rust)),
            ["convar.float_hex_negative_zero: stock float -0.0, Rust float 0.0"],
        )


    def test_reads_both_object_pool_runs_in_order(self):
        lines = [
            "OBJECT-POOL|empty|0", "OBJECT-POOL|done",
            "OBJECT-POOL|empty|0", "OBJECT-POOL|created|2",
            "\x1b[96m[script:object_pool] OBJECT-POOL|first-delete-immediate|2^7",
            "OBJECT-POOL|one-deleted|1", "OBJECT-POOL|both-deleted|0", "OBJECT-POOL|done",
        ]
        trace = native_parity.parse_object_pool("\n".join(lines), "capture")
        self.assertEqual(len(trace), 6)
        self.assertEqual(trace[3], ("first-delete-immediate", "2"))
        with self.assertRaisesRegex(ValueError, "incomplete or out-of-order"):
            native_parity.parse_object_pool("\n".join(lines[2:]), "capture")
        lines[0] = "OBJECT-POOL|empty|bogus"
        with self.assertRaisesRegex(ValueError, "malformed object pool record"):
            native_parity.parse_object_pool("\n".join(lines), "capture")


if __name__ == "__main__":
    unittest.main()
