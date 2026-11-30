"""Compare captured FXServer and Rust logs from the native parity fixture."""

import argparse
from pathlib import Path
import re
import sys


MARKER = "[native-parity] "
ANSI_CONTROL = re.compile(r"\x1b\[[0-?]*[ -/]*[@-~]")
CASE_IDS = frozenset({
    "runtime.game_build",
    "runtime.game_build_count",
    "runtime.timer_type",
    "runtime.timer_count",
    "runtime.timer_monotonic",
    "runtime.instance_type",
    "runtime.instance_count",
    "runtime.instance_stable",
    "runtime.instance_range",
    "file.resource_path_leaf",
    "file.missing_resource_path",
    "file.contents",
    "file.missing",
    "file.stopped_resource_read",
    "file.missing_resource_write",
    "convar.float_decimal",
    "convar.float_hex",
    "convar.float_hex_invalid",
    "convar.float_hex_negative_zero",
    "convar.float_hex_above_midpoint",
    "convar.float_hex_below_midpoint",
    "convar.float_underflow",
    "convar.float_subnormal",
    "convar.float_overflow",
    "convar.float_nan",
    "convar.float_infinity",
    "convar.float_omitted",
    "convar.float_integer_default",
    "runtime.duplicity",
    "runtime.duplicity_return_count",
    "runtime.game_name",
    "runtime.game_name_extra_argument",
    "hash.case_fold",
    "hash.nul",
    "hash.forward_slash",
    "hash.backslash",
    "metadata.count",
    "metadata.first",
    "metadata.second",
    "metadata.out_of_range",
    "metadata.case_sensitive",
    "metadata.nul_key",
    "metadata.nul_value",
    "metadata.custom",
    "metadata.missing_resource",
    "metadata.stopped",
    "metadata.stopped_state",
    "metadata.missing_null_key",
    "resource.count",
    "resource.index_zero",
    "resource.current_name",
    "resource.index_negative",
    "resource.index_at_count",
    "resource.state_own",
    "resource.state_missing",
    "convar.string",
    "convar.integer",
    "convar.boolean_nonzero",
    "convar.string_default",
    "convar.omitted_default",
    "convar.integer_default",
    "convar.false_default",
    "convar.true_default",
})
PASS_GROUPS = frozenset({
    "GetGameTimer, GetInstanceId, GetResourcePath, LoadResourceFile, SaveResourceFile",
    "GetGameBuildNumber, GetConvarFloat",
    "GetNumResourceMetadata, GetResourceMetadata",
    "IsDuplicityVersion, GetGameName, GetHashKey",
    "GetNumResources, GetResourceByFindIndex",
    "GetConvar, GetConvarInt, GetConvarBool",
})
VALUE_PATTERNS = {
    "integer": re.compile(r"0|-?[1-9][0-9]*"),
    "float": re.compile(r"-?(?:[0-9]+(?:\.[0-9]+)?(?:e[+-]?[0-9]+)?|inf|nan)"),
    "boolean": re.compile(r"true|false"),
    "nil": re.compile(r"nil"),
    "string": re.compile(r"0x(?:[0-9a-f]{2})*"),
}


def parse_trace(contents, label):
    results = {}
    completed_groups = set()
    for line_number, line in enumerate(contents.splitlines(), 1):
        if MARKER not in line:
            continue
        _, _, record = ANSI_CONTROL.sub("", line).partition(MARKER)
        record = re.sub(r"(?:\^[0-9])+$", "", record.rstrip())
        command, _, payload = record.strip().partition(" ")
        location = f"{label}:{line_number}"
        if command == "passed" and payload in PASS_GROUPS:
            if payload in completed_groups:
                raise ValueError(f"{location}: duplicate completion group {payload}")
            completed_groups.add(payload)
            continue
        fields = payload.split()
        if command != "value" or len(fields) != 3:
            raise ValueError(f"{location}: malformed probe record")
        scenario, kind, value = fields
        if scenario not in CASE_IDS:
            raise ValueError(f"{location}: unknown scenario {scenario}")
        if scenario in results:
            raise ValueError(f"{location}: duplicate scenario {scenario}")
        pattern = VALUE_PATTERNS.get(kind)
        if pattern is None or pattern.fullmatch(value) is None:
            raise ValueError(f"{location}: malformed value for {scenario}")
        results[scenario] = kind, value
    return results, completed_groups


def compare(stock, rust):
    stock_results, stock_groups = stock
    rust_results, rust_groups = rust
    for label, results, groups in (
        ("Stock FXServer", stock_results, stock_groups),
        ("FxServer-Rust", rust_results, rust_groups),
    ):
        for scenario in sorted(CASE_IDS - results.keys()):
            yield f"{label}: missing scenario {scenario}"
        for group in sorted(PASS_GROUPS - groups):
            yield f"{label}: missing completion group {group}"

    for scenario in sorted(stock_results.keys() & rust_results.keys()):
        expected_kind, expected_value = stock_results[scenario]
        actual_kind, actual_value = rust_results[scenario]
        if stock_results[scenario] != rust_results[scenario]:
            yield (
                f"{scenario}: stock {expected_kind} {expected_value}, "
                f"Rust {actual_kind} {actual_value}"
            )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("stock_log", type=Path, help="log from the stock FXServer run")
    parser.add_argument("rust_log", type=Path, help="log from the FxServer-Rust run")
    args = parser.parse_args()
    try:
        if args.stock_log.samefile(args.rust_log):
            raise ValueError("supply separate capture files from the two servers")
        stock = parse_trace(args.stock_log.read_text(encoding="utf-8-sig"), "Stock FXServer")
        rust = parse_trace(args.rust_log.read_text(encoding="utf-8-sig"), "FxServer-Rust")
        failures = list(compare(stock, rust))
    except (OSError, ValueError) as error:
        print(error, file=sys.stderr)
        return 1

    if failures:
        for failure in failures:
            print(failure, file=sys.stderr)
        return 1

    print(f"Matched all {len(CASE_IDS)} recorded scenarios in the two logs.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
