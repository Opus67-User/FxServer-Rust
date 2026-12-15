import argparse
import hashlib
import http.client
import json
import random
import re
import subprocess
import tempfile
from concurrent.futures import ThreadPoolExecutor
from math import ceil
from pathlib import Path
from statistics import median
from time import perf_counter


CASES = {
    "empty": (0, 0, 0, 0),
    "discover32": (32, 0, 0, 0),
    "start32": (32, 32, 0, 0),
    "server_only32": (32, 32, 0, 0),
    "start1": (1, 1, 0, 0),
    "one_script": (1, 1, 1, 0),
    "many_scripts": (1, 1, 128, 0),
    "one_stream": (1, 1, 0, 1),
    "many_streams": (1, 1, 0, 128),
}


def fixture(root, case):
    discovered, started, scripts, streams = CASES[case]
    resources = root / "resources"
    resources.mkdir(parents=True)
    names = [f"probe{i:03}" for i in range(discovered)]
    hashes = {}
    for name in names:
        resource = resources / name
        resource.mkdir()
        manifest = "fx_version 'cerulean'\ngame 'gta5'\n"
        if case == "server_only32":
            manifest += "server_only 'yes'\n"
        if scripts:
            manifest += "server_script 'part*.lua'\n"
            for index in range(scripts):
                body = "count = (count or 0) + 1\n" * (128 // scripts)
                if index == scripts - 1:
                    body += "assert(count == 128)\nprint('RESEARCH_SCRIPT_OK')\n"
                (resource / f"part{index:03}.lua").write_text(body, encoding="utf-8")
        (resource / "fxmanifest.lua").write_text(manifest, encoding="utf-8")
        if streams:
            directory = resource / "stream"
            directory.mkdir()
            for index in range(streams):
                filename = f"asset{index:03}.ytd"
                data = bytes([index % 256]) * (32 * 1024 * 1024 // streams)
                (directory / filename).write_bytes(data)
                hashes[filename] = hashlib.sha1(data).hexdigest()
    config = root / "server.toml"
    config.write_text(
        'bind = "127.0.0.1:0"\nlocal_game = true\nresources_dir = "resources"\n'
        + "start_resources = " + json.dumps(names[:started]) + "\n",
        encoding="utf-8",
    )
    return config, set(names[:started]), hashes


def listening(process, scripts, startup_lines=None):
    completed = False
    for line in process.stdout:
        if startup_lines is not None:
            startup_lines.append(line)
        completed |= b"RESEARCH_SCRIPT_OK" in line
        match = re.search(rb"HTTP status listening on http://127\.0\.0\.1:(\d+) \((\d+) resources discovered", line)
        if match:
            if scripts and not completed:
                raise RuntimeError("Script completion marker missing")
            return int(match[1]), int(match[2])
    raise RuntimeError("Server exited before listening")


def request(connection, method, path, body=None, headers=None):
    connection.request(method, path, body, headers or {})
    response = connection.getresponse()
    content = response.read()
    if response.status != 200:
        raise RuntimeError(f"{path} returned {response.status}")
    return content


def download(connection, hashes):
    accepted = request(connection, "POST", "/client", "method=initConnect&name=Perf&guid=42&protocol=12&gameName=gta5")
    headers = {"X-CitizenFX-Token": json.loads(accepted)["token"]}
    config = json.loads(request(connection, "POST", "/client", "method=getConfiguration&resources=probe000", headers))
    advertised = config["resources"][0]["streamFiles"]
    if {key: value["hash"] for key, value in advertised.items()} != hashes:
        raise RuntimeError("Unexpected stream configuration")
    timings = []
    for name, digest in hashes.items():
        start = perf_counter()
        data = request(connection, "GET", "/files/probe000/" + name, headers=headers)
        timings.append((perf_counter() - start) * 1000)
        if hashlib.sha1(data).hexdigest() != digest:
            raise RuntimeError("Downloaded bytes differ from the fixture")
    return {"download_ms": sum(timings), "file_p95_ms": sorted(timings)[ceil(.95 * len(timings)) - 1]}


def measure(binary, case, prepared, *, phases=False):
    config, expected, hashes = prepared
    with ThreadPoolExecutor(max_workers=1) as pool:
        start = perf_counter()
        process = subprocess.Popen(
            [binary, config], cwd=config.parent, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
        )
        try:
            port, count = pool.submit(listening, process, CASES[case][2]).result(timeout=60)
            if count != CASES[case][0]:
                raise RuntimeError(f"Unexpected discovery count {count}")
            connection = http.client.HTTPConnection("127.0.0.1", port, timeout=30)
            try:
                if phases:
                    listening_ms = (perf_counter() - start) * 1000
                    connection.connect()
                    connected_ms = (perf_counter() - start) * 1000
                status = request(connection, "GET", "/info.json")
                ready = (perf_counter() - start) * 1000
                actual = {name for name in json.loads(status)["resources"] if name.startswith("probe")}
                if expected != actual:
                    raise RuntimeError(f"Unexpected started resources {actual}")
                result = {"ready_ms": ready}
                if phases:
                    result.update(listening_ms=listening_ms, connect_ms=connected_ms - listening_ms,
                                  request_ms=ready - connected_ms)
                if hashes:
                    result.update(download(connection, hashes))
                return result
            finally:
                connection.close()
        finally:
            try:
                if process.poll() is None:
                    process.stdin.write(b"quit\n")
                    process.stdin.flush()
                    process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
            finally:
                process.stdin.close()
                process.stdout.close()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    samples = {case: [] for case in CASES}
    with tempfile.TemporaryDirectory() as directory:
        prepared = {case: fixture(Path(directory) / case, case) for case in CASES}
        for case in CASES:
            measure(binary, case, prepared[case])
        randomizer = random.Random(38781)
        for _ in range(9):
            order = list(CASES)
            randomizer.shuffle(order)
            for case in order:
                samples[case].append(measure(binary, case, prepared[case]))
    args.output.write_text(json.dumps(samples, indent=2) + "\n", encoding="utf-8")
    for case, rows in samples.items():
        print(case, {key: round(median(row[key] for row in rows), 2) for key in rows[0]})


if __name__ == "__main__":
    main()
