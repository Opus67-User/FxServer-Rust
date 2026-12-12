import argparse
import math
from dataclasses import dataclass
from pathlib import Path


@dataclass
class Sample:
    stage: str
    time: int
    driver: int
    observer: int
    owner: int
    players: int
    seated_in: int
    car: tuple
    ped: tuple
    viewer: tuple


def position(field):
    values = tuple(map(float, field.split(",")))
    if len(values) != 3 or not all(map(math.isfinite, values)):
        raise ValueError("invalid coordinates")
    return values


def parse_trace(log):
    samples = []
    for number, line in enumerate(log.splitlines(), 1):
        if "SCOPE|" not in line:
            continue
        fields = line.split("SCOPE|", 1)[1].split("|")
        if len(fields) != 11 or not fields[-1].startswith("end"):
            raise ValueError(f"malformed sample on line {number}")
        try:
            sample = Sample(fields[0], *map(int, fields[1:7]), *map(position, fields[7:10]))
        except ValueError as error:
            raise ValueError(f"invalid sample on line {number}") from error
        samples.append(sample)
    if not samples or samples[0].stage != "before" or samples[-1].stage != "after":
        raise ValueError("missing before or after sample")
    first = samples[0]
    if first.driver == first.observer or first.owner != first.driver:
        raise ValueError("expected separate observer and initial driver-owner")
    if abs(first.car[0] - 197) >= 3 or first.ped[0] > 850:
        raise ValueError("unexpected starting positions")
    crossed = None
    for index, row in enumerate(samples):
        if index and row.time <= samples[index - 1].time:
            raise ValueError("non-increasing server timer")
        if (row.driver, row.observer, row.players, row.seated_in) != (first.driver, first.observer, 2, 0):
            raise ValueError("expected the same two players and a driver on foot")
        if index == 0:
            continue
        stage = "tick"
        if crossed is None and row.ped[0] > 850:
            crossed = row.time
            stage = "crossed"
        elif crossed is not None:
            if row.ped[0] <= 850:
                raise ValueError("driver returned during observation")
            if row.time - crossed >= 3500 and index == len(samples) - 1:
                stage = "after"
        if row.stage != stage:
            raise ValueError(f"unexpected stage {row.stage} at {row.time} ms")
    return samples


def summarize(samples):
    crossed = next(row.time for row in samples if row.stage == "crossed")
    previous = None
    for row in samples:
        if row.stage != "tick" or row.owner != previous:
            yield (f"{row.time - crossed:+d} ms {row.stage} owner={row.owner} "
                   f"car={row.car} driver={row.ped} observer={row.viewer}")
        previous = row.owner
    drift = max(math.dist(row.car, samples[0].car) for row in samples)
    gap = max(b.time - a.time for a, b in zip(samples, samples[1:]))
    yield f"{len(samples)} samples, max vehicle displacement={drift:.2f}, max gap={gap} ms"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Summarize one ordinary scope exit per server log")
    parser.add_argument("logs", nargs="+", type=Path)
    for path in parser.parse_args().logs:
        try:
            trace = parse_trace(path.read_text(encoding="utf-8", errors="replace"))
        except (OSError, ValueError) as error:
            parser.error(f"{path}: {error}")
        print(path, *summarize(trace), sep="\n")
