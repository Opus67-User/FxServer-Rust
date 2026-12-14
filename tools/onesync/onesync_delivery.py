import argparse
from pathlib import Path

FIXTURES = Path(__file__).resolve().parents[2] / "tests" / "fixtures"
SCENARIOS = {
    "network-default": (
        "onesync_network_events",
        [
            "NETWORK-PROBE|rate-disconnect|Reliable network event overflow.",
            "NETWORK-PROBE|rate-accepted|200",
        ],
    ),
    "network-soft": (
        "onesync_network_events",
        ["NETWORK-PROBE|rate-accepted|10"],
    ),
    "state-fixed": (
        "onesync_bag_scope",
        ["OBS|count|10"],
    ),
    "state-soft": (
        "onesync-state-bags",
        ["STATE-BAG-PROBE|rate-accepted|100|100"],
    ),
}


def verify(scenario, lines):
    fixture, burst = SCENARIOS[scenario]
    expected = (FIXTURES / fixture / "live_expected.log").read_text(encoding="utf-8").splitlines()
    marker = expected[0].partition("|")[0] + "|"
    records = [line[line.index(marker):].strip() for line in lines if marker in line]
    baseline = records[:len(expected)]
    if fixture == "onesync_network_events":
        baseline.sort()
        expected.sort()
    if baseline != expected:
        raise ValueError(f"{scenario} baseline differs from {fixture}/live_expected.log")
    results = records[len(expected):]
    teardown = {
        "NETWORK-PROBE|rate-disconnect|Server shutting down: Quit command executed.",
        "NETWORK-PROBE|rate-disconnect|Exiting",
    }
    if scenario == "network-soft" and results and results[-1] in teardown:
        results.pop()
    if results != burst:
        raise ValueError(f"{scenario} expected {burst!r} after the baseline, got {results!r}")
    return len(expected), len(burst)


def main():
    parser = argparse.ArgumentParser(description="Check a single live OneSync server log including its burst trial.")
    parser.add_argument("scenario", choices=SCENARIOS)
    parser.add_argument("log", type=Path)
    args = parser.parse_args()
    try:
        with args.log.open(encoding="utf-8-sig", errors="replace") as stream:
            baseline, burst = verify(args.scenario, stream)
    except (OSError, ValueError) as error:
        parser.error(str(error))
    print(f"{args.scenario} matched {baseline} baseline and {burst} burst records")


if __name__ == "__main__":
    main()
