import argparse
from pathlib import Path
import re


ROW = re.compile(r"lifetime\|(lua|js)\|(511|512)\|(first|latest|previous)\|(true|false)\|([^\s^]*)")


def read_logs(paths):
    cases = {}
    for owner, path in zip(("js", "lua"), paths, strict=True):
        rows = [
            (count, target, value if ok == "true" else None)
            for sender, count, target, ok, value in ROW.findall(path.read_text(errors="replace"))
            if sender == owner
        ]
        expected = [(str(i), name) for i in (511, 512) for name in ("first", "latest")]
        if [(i, name) for i, name, _ in rows] != expected * 2 + [("512", "previous")]:
            raise ValueError(f"{path}: incomplete or out-of-order {owner} observations: {rows}")
        for index, (count, target, value) in enumerate(rows):
            phase = "startup" if index < len(expected) else "restart"
            case = f"{owner}/{phase}/{count}/{target}"
            if target == "latest" and value != count:
                raise ValueError(f"{path}: fresh control {case} returned {value!r}")
            if target == "previous" and value is not None:
                raise ValueError(f"{path}: stale handle {case} returned {value!r}")
            cases[case] = value
    return cases


def main():
    parser = argparse.ArgumentParser(
        description="Capture two clean server.cfg runs. Restart lifetime_js in one and lifetime_lua in the other, "
        "waiting for each batch to finish. Compare callback results and call success only."
    )
    parser.add_argument("rust", nargs=2, type=Path, help="JS restart log then Lua restart log")
    parser.add_argument("--stock", nargs=2, type=Path, metavar=("JS_LOG", "LUA_LOG"))
    args = parser.parse_args()
    results = read_logs(args.rust)
    for case, value in results.items():
        print(case, "failed" if value is None else repr(value))
    if args.stock:
        reference = read_logs(args.stock)
        mismatches = [case for case in reference if results[case] != reference[case]]
        for case in mismatches:
            print(f"{case}: stock={reference[case]!r} rust={results[case]!r}")
        if mismatches:
            raise SystemExit(f"{len(mismatches)} of {len(results)} observations differ")


if __name__ == "__main__":
    main()
