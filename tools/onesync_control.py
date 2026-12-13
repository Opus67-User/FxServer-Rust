import argparse
from collections import defaultdict
from difflib import unified_diff
from pathlib import Path
import re


FIXTURES = Path(__file__).resolve().parents[1] / "tests" / "fixtures"
SCENARIOS = {
    "legacy": ("onesync_control_live", ("PROBE", "LIVE")),
    "big": ("onesync_control_live", ("PROBE", "LIVE")),
    "attachment": ("onesync_attach_live", ("CHECK",)),
    "removal": ("onesync_removal", ("CHECK",)),
    "hashes": ("native_bridge_entities", ("ENTITY-HASH",)),
}
SCOPE = ("LIVE|playerEnteredScope|", "LIVE|playerLeftScope|")
MARKERS = {"PROBE|primary", "PROBE|disconnect", "PROBE|done", "CHECK|done"}


def capture(path, scenario, reference=False):
    _, markers = SCENARIOS[scenario]
    pattern = re.compile(r"\b(?:" + "|".join(markers) + r")\|.*")
    streams = defaultdict(list)
    for line in path.read_text(encoding="utf-8-sig", errors="replace").splitlines():
        line = re.sub(r"\x1b\[[0-9;]*m|\^[0-9]", "", line)
        match = pattern.search(line)
        if not match:
            continue
        row = match[0].strip()
        channel = "main"
        if row.startswith(SCOPE):
            if reference and scenario == "legacy":
                continue
            channel = "scope " + row.split("|", 2)[2]
        elif row.startswith("LIVE|") and "." in row.split("|")[1]:
            channel = row.split("|")[1].split(".")[0]
        streams[channel].append(row)
    return dict(streams)


def compare(path, scenario):
    fixture, _ = SCENARIOS[scenario]
    expected = capture(FIXTURES / fixture / "stock-38781.txt", scenario, True)
    observed = capture(path, scenario)
    count = sum(row not in MARKERS for rows in expected.values() for row in rows)
    differences = []
    for channel in sorted(expected.keys() | observed.keys()):
        differences.extend(unified_diff(
            expected.get(channel, []), observed.get(channel, []),
            fromfile=f"stock {channel}", tofile=f"observed {channel}", lineterm="",
        ))
    return count, differences


def check_loss(path, mode):
    kinds = {"create", "sync", "remove"}
    lost, recovered, reported = {}, set(), set()
    observed = []
    peer = vehicle = None
    for line in path.read_text(encoding="utf-8-sig").splitlines():
        if not line.startswith("WIRE "):
            continue
        _, _, client, action, *fields = line.split()
        if peer is None:
            peer = client
        if client != peer:
            raise ValueError("mixed observer ports")
        if action == "mode":
            observed.extend(fields)
        elif action == "missing":
            kind, frame, first, last = fields
            if kind not in lost or not int(first) <= lost[kind] <= int(last) <= int(frame):
                raise ValueError("unexpected loss report")
            reported.add(kind)
        elif action in ("drop", "sent"):
            kind, object_id, frame, _, _, size = fields
            if vehicle is None:
                vehicle = object_id
            if object_id != vehicle or kind not in kinds:
                raise ValueError("unexpected vehicle record")
            if action == "drop":
                if kind in lost:
                    raise ValueError("duplicate drop")
                lost[kind] = int(frame)
            elif kind in lost and int(frame) > lost[kind] and (kind != "sync" or int(size) > 0):
                recovered.add(kind)
        else:
            raise ValueError(f"unknown wire action {action}")
    if observed != [mode] or recovered != kinds or reported != (kinds if mode == "nak" else set()):
        raise ValueError(f"modes {observed}, dropped {lost}, recovered {recovered}, reported {reported}")


def main():
    parser = argparse.ArgumentParser(description="Compare one local OneSync fixture with FXServer 38781")
    parser.add_argument("scenario", choices=SCENARIOS)
    parser.add_argument("log", type=Path)
    parser.add_argument("--loss", type=Path, help="verify a fixed-slot vehicle proxy log")
    parser.add_argument("--mode", choices=("arq", "nak"))
    args = parser.parse_args()
    if args.loss or args.mode:
        if not (args.loss and args.mode and args.scenario == "legacy"):
            parser.error("--loss and --mode require each other and the legacy scenario")
        try:
            check_loss(args.loss, args.mode)
        except ValueError as error:
            parser.error(str(error))
        print(f"{args.mode}: all three vehicle drops and replacements verified")
    count, differences = compare(args.log, args.scenario)
    if differences:
        raise SystemExit("\n".join(differences))
    print(f"{args.scenario}: {count}/{count} stock observations matched")


if __name__ == "__main__":
    main()
