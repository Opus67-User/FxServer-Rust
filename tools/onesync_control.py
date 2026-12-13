import argparse
from collections import defaultdict
from difflib import unified_diff
from pathlib import Path
import re


FIXTURES = Path(__file__).resolve().parents[1] / "tests" / "fixtures"
SCENARIOS = {
    "legacy": ("onesync_control_live", ("PROBE", "LIVE")),
    "big": ("onesync_control_live", ("PROBE", "LIVE")),
    "lifetimes": ("audit_onesync", ("OBS", "AUDIT")),
    "lifetimes-big": ("audit_onesync", ("OBS", "AUDIT")),
    "group": ("onesync_owner_group", ("CHECK",)),
    "train": ("onesync_clone_types_live", ("CHECK",)),
    "handoff": ("onesync_handoff_live", ("CHECK",)),
    "attachment": ("onesync_attach_live", ("CHECK",)),
    "removal": ("onesync_removal", ("CHECK",)),
    "hashes": ("native_bridge_entities", ("ENTITY-HASH",)),
}
SCOPE = ("LIVE|playerEnteredScope|", "LIVE|playerLeftScope|")
MARKERS = {"PROBE|primary", "PROBE|disconnect", "PROBE|done", "CHECK|done"}


def capture(path, scenario, reference=False):
    _, markers = SCENARIOS[scenario]
    pattern = re.compile(r"\b(?:" + "|".join(markers) + r")\|.*")
    if scenario in ("lifetimes", "lifetimes-big"):
        pattern = re.compile(r"\b(?:OBS\||AUDIT\||GLOBAL: \d+/\d+ object IDs used/sent).*")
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


def handoff_errors(path):
    received = set()
    generations = {}
    last_sequence = 0
    for line in path.read_text(encoding="utf-8-sig", errors="replace").splitlines():
        if "TRACE|sample|" not in line:
            continue
        line = re.sub(r"\x1b\[[0-9;]*m|\^[0-9]", "", line)
        fields = line.split("TRACE|sample|", 1)[1].strip().split("|")
        if len(fields) != 9:
            yield f"malformed sample {fields}"
            continue
        step, seq, _, peer, _, generation, state, x, owner = fields
        if not seq.isdecimal() or not 1 <= int(seq) <= 32 or peer not in ("1", "2"):
            yield f"unexpected sample {fields}"
            continue
        sequence = int(seq)
        turn = (sequence + 1) // 2
        expected = "1" if turn % 2 else "2"
        if (sequence, peer) in received or sequence < last_sequence:
            yield f"repeated or reordered sample {sequence} from {peer}"
        last_sequence = sequence
        received.add((sequence, peer))
        if (step != str(turn) or owner != expected or state != f"{int(peer == expected)}/{expected}"
                or x != ("212" if expected == "1" else "202")
                or generations.setdefault((turn, peer), generation) != generation):
            yield f"unstable handoff {turn} from {peer}: {fields}"
    if len(received) != 64:
        yield f"expected 64 distinct client samples, got {len(received)}"


def compare(path, scenario):
    fixture, _ = SCENARIOS[scenario]
    reference = {
        "train": "train-stock-38781.txt",
        "lifetimes": "lifetimes-stock-38781.txt",
        "lifetimes-big": "lifetimes-big-stock-38781.txt",
    }.get(scenario, "stock-38781.txt")
    expected = capture(FIXTURES / fixture / reference, scenario, True)
    observed = capture(path, scenario)
    count = sum(row not in MARKERS and row != "AUDIT|done" for rows in expected.values() for row in rows)
    differences = list(handoff_errors(path)) if scenario == "handoff" else []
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
