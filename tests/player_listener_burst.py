import argparse
from concurrent.futures import ThreadPoolExecutor
from http.client import HTTPConnection
import json
from pathlib import Path
import re
import subprocess
import tempfile
from threading import Barrier
import time


def listeners(process, log):
    deadline = time.monotonic() + 30
    while process.poll() is None and time.monotonic() < deadline:
        ports = re.findall(rb"HTTP status listening on http://127\.0\.0\.1:(\d+)", log.read_bytes())
        if len(set(ports)) == 2:
            return [int(port) for port in sorted(set(ports))]
        time.sleep(0.05)
    raise RuntimeError("Two loopback HTTP listeners did not start")


def players(port, barrier):
    connection = HTTPConnection("127.0.0.1", port, timeout=10)
    try:
        connection.connect()
        barrier.wait(timeout=10)
        connection.request("GET", "/players.json")
        response = connection.getresponse()
        body = response.read()
        if response.status == 200 and json.loads(body) == []:
            return 200
        if response.status == 429 and body == b"Rate limit exceeded.":
            return 429
        raise AssertionError((port, response.status, body))
    finally:
        connection.close()


def probe(binary, default_proxy):
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        (root / "resources").mkdir()
        (root / "server.cfg").write_text(
            "endpoint_add_tcp 127.0.0.1:0\n" * 2
            + "endpoint_add_udp 127.0.0.1:0\n"
            'sv_master1 ""\nsv_registerMulticastDns false\n'
            "set ratelimiter_http_players_rate 0.02\n"
            "set ratelimiter_http_players_burst 10\n"
            + ("" if default_proxy else 'set sv_proxyIPRanges ""\n'),
            encoding="ascii",
        )
        log = root / "server.log"
        with log.open("wb") as output, subprocess.Popen(
            [binary, "+exec", "server.cfg"], cwd=root, stdin=subprocess.PIPE,
            stdout=output, stderr=subprocess.STDOUT,
        ) as process:
            try:
                ports = listeners(process, log)
                barrier = Barrier(12)
                with ThreadPoolExecutor(max_workers=12) as pool:
                    statuses = list(pool.map(players, ports * 6, [barrier] * 12))
                accepted = 12 if default_proxy else 10
                if sorted(statuses) != [200] * accepted + [429] * (12 - accepted):
                    raise AssertionError(statuses)
                print(f"{default_proxy=}, two listeners, six requests each, {accepted} empty lists, {12 - accepted} HTTP 429")
            finally:
                try:
                    process.communicate(b"quit\n", timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    binary = parser.parse_args().binary.resolve(strict=True)
    probe(binary, default_proxy=True)
    probe(binary, default_proxy=False)
