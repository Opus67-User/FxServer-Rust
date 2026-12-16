import argparse
from collections import Counter
import http.client
import json
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import time
import unittest

try:
    import msgpack
except ModuleNotFoundError:
    from pip._vendor import msgpack


def sample(memory):
    return {
        "ticks": [0, 1],
        "threads": [{"thread_id": 7, "name": "worker"}, {"thread_id": 8, "name": "other"}],
        "events": [
            [7, 0, 10, "", "", 0],
            [7, 1, 11, "example", "tick", memory],
            [8, 3, 12, "nested", "", -memory],
            [7, 2, 13, "", "", 0],
            [8, 4, 14, "", "", 0],
            [7, 5, 15, "", "", 0],
        ],
    }


def describe(source, profile):
    events = profile["events"]
    print(source, "kinds", dict(Counter(row[1] for row in events)),
          "nonzero counters", sum(row[5] != 0 for row in events),
          "threads", profile["threads"])


def probe(root, server, options):
    check = unittest.TestCase()
    log = root / "console.log"

    def command(line, marker):
        offset = log.stat().st_size if line else 0
        if line:
            server.stdin.write((line + "\n").encode())
            server.stdin.flush()
        deadline = time.monotonic() + 30
        while time.monotonic() < deadline:
            output = log.read_bytes()[offset:].decode(errors="replace")
            if marker in output:
                return output
            if server.poll() is not None or "profiler view failed" in output:
                break
            time.sleep(0.05)
        raise RuntimeError(f"Missing {marker}: {output[-1000:]}")

    startup = command("", "HTTP status listening on")
    port = int(re.search(r"listening on http://127\.0\.0\.1:(\d+)", startup)[1])

    def view(data):
        (root / "incoming.mp").write_bytes(data)
        command("profiler view incoming.mp", "Building profile results")
        connection = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
        try:
            connection.request("GET", "/profileData.json")
            response = connection.getresponse()
            check.assertEqual(response.status, 200)
            return json.load(response)["traceEvents"]
        finally:
            connection.close()

    command("profiler record start", "CHECK|bytes|131072")
    command("profiler record stop", "Stopped the recording")
    command("profiler save rust.mp", "Save complete")
    data = (root / "rust.mp").read_bytes()
    profile = msgpack.unpackb(data, raw=False)
    describe("Rust", profile)
    check.assertEqual({row[1] for row in profile["events"]}, {0, 3, 4, 5})
    check.assertEqual(sum(row[3] == "fixture.allocate" for row in profile["events"]), 8)
    check.assertTrue(all(row[5] == 0 for row in profile["events"]))
    check.assertEqual(profile["threads"], [])
    if options.export:
        with options.export.open("xb") as file:
            file.write(data)

    events = view(msgpack.packb(sample(131072)))
    check.assertEqual(events, view(msgpack.packb(sample(0))))
    check.assertEqual(
        [(e["tid"], e["args"]["name"]) for e in events if e["ph"] == "M" and e["tid"] in (7, 8)],
        [(7, "worker"), (8, "other")],
    )
    check.assertEqual(
        [(e["tid"], e["ts"], e["ph"], e["name"]) for e in events if e["ph"] != "M"],
        [(7, 10, "I", "BeginFrame"), (7, 11, "B", "tick (example)"),
         (8, 12, "B", "nested"), (7, 13, "E", "tick (example)"),
         (8, 14, "E", "nested"), (7, 15, "I", "DrawFrame")],
    )
    print("Synthetic import: six kinds, two threads, identical JSON with and without counters")
    if options.capture:
        data = options.capture.read_bytes()
        profile = msgpack.unpackb(data, raw=False)
        describe("External input", profile)
        events = view(data)
        for thread in profile["threads"]:
            check.assertTrue(any(e["name"] == "thread_name" and e["tid"] == thread["thread_id"]
                                 and e["args"]["name"] == thread["name"] for e in events))
        check.assertEqual(sum(e["ph"] != "M" for e in events), len(profile["events"]))
        print("Imported events", len(profile["events"]))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("--capture", type=Path, help="Local MessagePack capture to import")
    parser.add_argument("--export", type=Path, help="New Rust capture file for stock profiler view")
    options = parser.parse_args()
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        shutil.copytree(Path(__file__).parent / "fixtures/profile_memory", root / "resources/profile_memory")
        (root / "server.toml").write_text("bind = '127.0.0.1:0'\nstart_resources = ['profile_memory']\n")
        with (root / "console.log").open("wb") as log:
            with subprocess.Popen([options.binary.resolve()], cwd=root, stdin=subprocess.PIPE,
                                  stdout=log, stderr=log) as server:
                try:
                    probe(root, server, options)
                finally:
                    server.kill()


if __name__ == "__main__":
    main()
