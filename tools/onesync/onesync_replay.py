import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import time
from itertools import zip_longest

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "tests" / "fixtures"
CASES = (
    ("rpc_inventory", "rpc_inventory", "RPC_INVENTORY", "drives_rpc_inventory_comparison"),
    ("onesync-entity-creation", "entity_create_probe", "ENTITY_CREATION", "drives_entity_creation_comparison_peer"),
    ("onesync-entity-release", "release_probe", "ENTITY_RELEASE", "drives_entity_release_comparison_peer"),
    ("entity-attachment-query", "entity_attachment_probe", "ENTITY_ATTACHMENT", "drives_entity_attachment_comparison_peer"),
    ("game-event-policy", "game_event_policy", "GAME_EVENT_POLICY", "drives_game_event_policy_comparison"),
    ("onesync-array-wire", "array_wire", "ARRAY", "drives_stock_array_comparison"),
    ("onesync-aircraft-lock-on", "aircraft_lock_on", "AIRCRAFT_LOCK_ON", "drives_aircraft_lock_on_comparison_peer"),
    ("onesync-aircraft-controls", "aircraft_controls", "AIRCRAFT_CONTROLS", "drives_aircraft_controls_comparison_peer"),
    ("onesync-boat-condition", "native_boat_condition", "BOAT_CONDITION", "drives_boat_condition_comparison_peer"),
    ("onesync-train-deletion", "train_deletion_probe", "TRAIN_STATE", "drives_train_deletion_comparison_peer"),
    ("ped-relationship-group", "ped_relationship_probe", "PED_RELATIONSHIP", "drives_ped_relationship_comparison_peer"),
    ("onesync-ped-task-reset", "native_ped_task_reset", "PED_TASK_RESET", "drives_ped_task_reset_comparison_peers"),
    ("onesync-ped-protection", "native_ped_protection", "PED_PROTECTION", "drives_ped_protection_comparison_peers"),
    ("onesync-player-control", "native_player_control", "PLAYER_CONTROL", "drives_player_control_comparison_peers"),
    ("onesync-vehicle-access", "native_vehicle_access", "VEHICLE_ACCESS", "drives_vehicle_access_comparison_peers"),
    ("onesync-ped-movement", "native_ped_movement", "PED_MOVEMENT", "drives_ped_movement_comparison_peers"),
    ("onesync-entity-physics", "native_entity_physics", "ENTITY_PHYSICS", "drives_entity_physics_comparison_peers"),
    ("onesync-ped-combat", "native_ped_combat", "PED_COMBAT", "drives_ped_combat_comparison_peers"),
)


def executable(*args):
    build = subprocess.run(
        ["cargo", *args, "--locked", "--bin", "fxserver-rust", "--message-format=json-render-diagnostics"],
        cwd=ROOT, stdout=subprocess.PIPE, text=True, check=True,
    )
    paths = [record["executable"] for record in map(json.loads, build.stdout.splitlines())
             if record.get("executable") and record["target"]["name"] == "fxserver-rust"]
    path, = paths
    return path


def address(server, log):
    deadline = time.monotonic() + 15
    while server.poll() is None and time.monotonic() < deadline:
        match = re.search(rb"UDP discovery listening on (127\.0\.0\.1:\d+)\r?\n", log.read_bytes())
        if match:
            return match[1].decode()
        time.sleep(0.02)
    raise RuntimeError(log.read_text(errors="replace")[-1200:] or "server startup timed out")


def run_case(binary, tests, dictionary, case, width, root, arq, build=3889):
    fixture, name, variable, driver = case
    source = FIXTURES / fixture
    reference = "expected.log" if variable == "ENTITY_CREATION" else "stock.log"
    expected = (source / reference).read_text(encoding="utf-8").splitlines()
    marker = expected[0].split("|")[0] + "|"
    shutil.copytree(source if (source / "fxmanifest.lua").is_file() else source / name, root / "resources" / name)
    shutil.copyfile(dictionary, root / "dict.bin")
    (root / "server.toml").write_text(f"""bind = "127.0.0.1:0"
local_game = true
max_clients = 4
local_onesync = true
local_onesync_extended_ids = {str(width == 16).lower()}
onesync_dictionary = "dict.bin"
start_resources = ["{name}"]
[convars]
onesync_automaticResend = "{str(arq).lower()}"
sv_enforceGameBuild = "{build}"
sv_defaultGameBuild = ""
sv_replaceExeToSwitchBuilds = "true"
""", encoding="utf-8")
    environment = {k: v for k, v in os.environ.items() if not k.upper().startswith("CFX_")}
    log = root / "server.log"
    with log.open("wb") as output, subprocess.Popen(
        [binary, "server.toml"], cwd=root, env=environment, stdin=subprocess.PIPE, stdout=output, stderr=subprocess.STDOUT,
    ) as server:
        try:
            endpoint = address(server, log)
            if variable == "RPC_INVENTORY":
                environment["FX_RPC_INVENTORY_BUILD"] = str(build)
            if variable == "GAME_EVENT_POLICY":
                environment["FX_GAME_EVENT_POLICY_ARQ"] = str(int(arq))
                for verb in ("block", "unblock"):
                    server.stdin.write(f"add_ace resource.{name} command.{verb}_net_game_event allow\n".encode())
                server.stdin.flush()
            peer = subprocess.run(
                [tests, driver, "--ignored", "--nocapture"], cwd=root, timeout=40,
                env={**environment, f"FX_{variable}_ADDRESS": endpoint},
                stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace",
            )
            if peer.returncode or "test result: ok. 1 passed;" not in peer.stdout or server.poll() is not None:
                raise RuntimeError(peer.stdout[-1000:] + log.read_text(errors="replace")[-500:])
        finally:
            server.terminate()
    trace = peer.stdout if variable in ("ARRAY", "GAME_EVENT_POLICY", "RPC_INVENTORY") else log.read_text(encoding="utf-8")
    actual = [line[line.index(marker):] for line in trace.splitlines() if marker in line]
    differences = 0
    for index, (want, got) in enumerate(zip_longest(expected, actual), 1):
        if variable == "RPC_INVENTORY" and want and "|RemoveBlip|" in want:
            if not want.endswith("|ffffffff") or got != want[:-8] + "02000000":
                raise RuntimeError(f"unexpected RemoveBlip comparison {want!r}, {got!r}")
            differences += 1
            continue
        if want != got:
            raise RuntimeError(f"line {index} expected {want!r}, got {got!r}")
    if variable == "RPC_INVENTORY":
        if len(actual) != 156 or differences != 2:
            raise RuntimeError("expected named and hash coverage of all 78 RPC entries")
        print(f"RPC {width} bits: 2 intentional RemoveBlip differences verified")
    return len(actual) - differences


def main():
    parser = argparse.ArgumentParser(description="Replay saved OneSync records against isolated Rust loopback servers.")
    parser.add_argument("dictionary", type=Path)
    parser.add_argument("--arq", action="store_true", help="Enable positive acknowledgments on the Rust server")
    parser.add_argument("--case", choices=[case[0] for case in CASES], action="append")
    parser.add_argument("--rpc-build", type=int, action="append",
                        help="Replay rpc_inventory for this GTA build (repeatable)")
    args = parser.parse_args()
    if args.rpc_build:
        if args.case and args.case != ["rpc_inventory"]:
            parser.error("--rpc-build requires the rpc_inventory case alone")
        if any(not 0 < build <= 65535 for build in args.rpc_build):
            parser.error("--rpc-build needs a positive 16-bit build number")
        args.case = ["rpc_inventory"]
    if not args.dictionary.is_file():
        parser.error("provide the raw GTA V clone dictionary file")
    binary = executable("build")
    tests = executable("test", "--no-run")
    failures = total = 0
    for case in CASES:
        if args.case and case[0] not in args.case:
            continue
        for build in args.rpc_build or [3889]:
            if args.rpc_build:
                print("RPC build", build, flush=True)
            for width in (13, 16):
                try:
                    with tempfile.TemporaryDirectory() as directory:
                        count = run_case(binary, tests, args.dictionary, case, width, Path(directory), args.arq, build)
                    print(case[0], width, count, "matched", flush=True)
                    total += count
                except (RuntimeError, subprocess.TimeoutExpired) as error:
                    print(case[0], width, error, flush=True)
                    failures += 1
    print(f"{total} matching records in successful runs, {failures} failed runs")
    return int(bool(failures))


if __name__ == "__main__":
    raise SystemExit(main())
