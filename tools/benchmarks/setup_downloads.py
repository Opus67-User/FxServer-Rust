DESCRIPTION = """Compare pre-1ac28c46b and cf5cccb95 cold download schedules. Requires psutil.

Synthetic HTTP bodies, one server process, no TLS, extraction or execution.
Disk rates count logical file reads and writes, including cached I/O. Network
rates count HTTP body bytes. CPU percent is relative to one logical core.
"""

import argparse
import hashlib
import json
import multiprocessing
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor, wait
from http.client import HTTPConnection
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from statistics import median

import psutil


MIB = 1024**2
BLOCK = 256 * 1024
SIZES = {"runtime": 24 * MIB, "dictionary": MIB, "node": 20 * MIB}
DATA = {key: bytes([i]) * BLOCK for i, key in enumerate(SIZES, 1)}
SCHEDULES = {
    "paired": (("runtime",), ("dictionary", "node")),
    "independent": (("runtime",), ("dictionary",), ("node",)),
}


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        key = self.path.removeprefix("/")
        if key not in SIZES:
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Length", str(SIZES[key]))
        self.end_headers()
        server = self.server
        stream_deadline = time.perf_counter()
        for _ in range(SIZES[key] // BLOCK):
            with server.lock:
                server.deadline = max(server.deadline, time.perf_counter()) + BLOCK / server.rate
                deadline = server.deadline
            stream_deadline = max(stream_deadline, time.perf_counter()) + BLOCK / server.stream_rate
            due = max(deadline, stream_deadline)
            time.sleep(max(0, due - time.perf_counter()))
            self.wfile.write(DATA[key])


def serve(pipe, rate, stream_rate, stop):
    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        server.lock = threading.Lock()
        server.deadline = 0
        server.rate = rate * MIB
        server.stream_rate = stream_rate * MIB
        server.timeout = 0.1
        pipe.send(server.server_port)
        pipe.close()
        while not stop.is_set():
            server.handle_request()


def trial(port, schedule, expected):
    process = psutil.Process()
    lock = threading.Lock()
    received = written = verified = active = peak_active = 0

    def fetch_group(group):
        nonlocal received, written, verified, active, peak_active
        for key in group:
            with lock:
                active += 1
                peak_active = max(active, peak_active)
            path = Path(directory, key)
            client = HTTPConnection("127.0.0.1", port, timeout=15)
            try:
                client.request("GET", "/" + key)
                with client.getresponse() as response, path.open("xb") as output:
                    if response.status != 200 or response.length != SIZES[key]:
                        raise ValueError(f"Invalid response for {key}")
                    while data := response.read(BLOCK):
                        with lock:
                            received += len(data)
                        count = output.write(data)
                        with lock:
                            written += count
            finally:
                client.close()
            digest = hashlib.sha256()
            with path.open("rb") as source:
                while data := source.read(BLOCK):
                    digest.update(data)
                    with lock:
                        verified += len(data)
            if digest.digest() != expected[key]:
                raise ValueError(f"Invalid file for {key}")
            with lock:
                active -= 1

    def snapshot():
        cpu = process.cpu_times()
        with lock:
            return time.perf_counter(), cpu.user + cpu.system, received, written, verified

    with tempfile.TemporaryDirectory() as directory:
        samples = [snapshot()]
        rss = process.memory_info().rss
        with ThreadPoolExecutor(max_workers=3) as pool:
            jobs = [pool.submit(fetch_group, group) for group in SCHEDULES[schedule]]
            while not all(job.done() for job in jobs):
                wait(jobs, timeout=0.1)
                samples.append(snapshot())
                rss = max(rss, process.memory_info().rss)
            for job in jobs:
                job.result()
        if not received == written == verified == sum(SIZES.values()):
            raise ValueError("Incomplete transfer")
    if len(samples) > 2 and samples[-1][0] - samples[-2][0] < 0.05:
        samples.pop(-2)

    def peak(index):
        return max((b[index] - a[index]) / (b[0] - a[0]) for a, b in zip(samples, samples[1:]))

    return {
        "seconds": samples[-1][0] - samples[0][0],
        "cpu_seconds": samples[-1][1] - samples[0][1],
        "peak_cpu_pct": peak(1) * 100,
        "peak_rx_mib_s": peak(2) / MIB,
        "peak_write_mib_s": peak(3) / MIB,
        "peak_read_mib_s": peak(4) / MIB,
        "peak_rss_mib": rss / MIB,
        "peak_tasks": peak_active,
        "verified_bytes": verified,
    }


def main():
    parser = argparse.ArgumentParser(description=DESCRIPTION)
    parser.add_argument("--rounds", type=int, default=3)
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("--rounds must be positive")
    expected = {}
    for key, size in SIZES.items():
        digest = hashlib.sha256()
        for _ in range(size // BLOCK):
            digest.update(DATA[key])
        expected[key] = digest.digest()
    for profile, rate, stream in (("slow", 12, 8), ("fast", 96, 64)):
        reader, writer = multiprocessing.Pipe(duplex=False)
        stop = multiprocessing.Event()
        server = multiprocessing.Process(target=serve, args=(writer, rate, stream, stop))
        server.start()
        writer.close()
        results = {name: [] for name in SCHEDULES}
        try:
            port = reader.recv()
            for i in range(args.rounds):
                for name in reversed(SCHEDULES) if i % 2 else SCHEDULES:
                    row = trial(port, name, expected)
                    results[name].append(row)
                    print(json.dumps(dict(profile=profile, schedule=name, trial=i + 1, **row)), flush=True)
        finally:
            reader.close()
            stop.set()
            server.join()
        if server.exitcode:
            raise RuntimeError(f"Loopback server exited with {server.exitcode}")
        for name, rows in results.items():
            summary = {k: round(median(row[k] for row in rows), 3) for k in rows[0]}
            print(json.dumps(dict(profile=profile, schedule=name, median=summary)))


if __name__ == "__main__":
    main()
