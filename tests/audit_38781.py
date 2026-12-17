import argparse
from http.client import HTTPResponse
import json
from pathlib import Path
import re
import shutil
import socket
import subprocess
import tempfile
import time


RESOURCE = "audit_38781_events"
LISTENERS = ("outer", "inner", "resumed", "returned", "promise", "immediate")
LUA = {"manifest", "manifest-call", "clear", "proxy", "proxy-input"} | {
    f"{kind}-{case}" for kind in ("entity", "player") for case in ("tag", "roundtrip", "write")
}


def records(log, listeners_only=False):
    found = {}
    stages = []
    for line in log.splitlines():
        _, marker, row = re.sub(r"\x1b\[[0-?]*[ -/]*[@-~]", "", line).partition("AUDIT38781|")
        if not marker:
            continue
        row = re.sub(r"(?:\^[0-9])+$", "", row.rstrip())
        key, _, value = row.partition("|")
        if key == "listener":
            stage, _, value = value.partition("|")
            stages.append(stage)
            key = "listener|" + stage
        elif listeners_only or key not in LUA:
            continue
        expected = 2 if key in {"manifest", "manifest-call"} else 3 if key.startswith("listener|") else 4
        if key in found or len(value.split("|")) != expected:
            raise ValueError(f"Duplicate or malformed observation {key}")
        found[key] = value
    if set(stages) != set(LISTENERS):
        raise ValueError(f"Unexpected listener sequence {stages}")
    if not listeners_only and (missing := LUA - found.keys()):
        raise ValueError(f"Missing Lua observations {sorted(missing)}")
    return found


def compare(paths, listeners_only):
    reference, rust = [
        records(path.read_text(encoding="utf-8", errors="replace"), listeners_only)
        for path in paths
    ]
    differences = [key for key, value in reference.items() if value != rust[key]]
    orders = [[key for key in log if key.startswith("listener|")] for log in (reference, rust)]
    if orders[0] != orders[1]:
        print(f"Listener order differs  reference={orders[0]}  Rust={orders[1]}")
    for key in differences:
        print(f"{key}  reference={reference[key]}  Rust={rust[key]}")
    print(f"Matched {len(reference) - len(differences)}/{len(reference)} observations")
    return int(bool(differences) or orders[0] != orders[1])


def measure(port):
    for version in ("1.0", "1.1"):
        request = (f"GET /{RESOURCE}/ HTTP/{version}\r\n"
                   f"Host: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n")
        with socket.create_connection(("127.0.0.1", port), timeout=5) as connection:
            start = time.monotonic()
            connection.sendall(request.encode("ascii"))
            with HTTPResponse(connection) as response:
                response.begin()
                headers = time.monotonic() - start
                body = response.read(3)
                finished = time.monotonic() - start
                if response.status != 202 or body != b"ok":
                    raise ValueError(f"Unexpected HTTP/{version} response {response.status}, {body!r}")
            print(f"HTTP/{version} 202 headers_ms={headers * 1000:.1f} body_ms={finished * 1000:.1f}")


def capture(binary):
    node = shutil.which("node")
    if not node:
        raise RuntimeError("Node is required on PATH")
    with tempfile.TemporaryDirectory() as work:
        root = Path(work)
        fixture = Path(__file__).parent / "fixtures" / RESOURCE
        shutil.copytree(fixture, root / "resources" / RESOURCE)
        (root / "server.toml").write_text(
            f'bind="127.0.0.1:0"\nstart_resources=["{RESOURCE}"]\nnode_executable={json.dumps(node)}\n',
            encoding="utf-8",
        )
        log = root / "server.log"
        with log.open("wb") as stream, subprocess.Popen(
            [binary.resolve(strict=True), "server.toml"], cwd=root, stdin=subprocess.PIPE,
            stdout=stream, stderr=subprocess.STDOUT,
        ) as server:
            try:
                deadline = time.monotonic() + 20
                while True:
                    output = log.read_text(encoding="utf-8", errors="replace")
                    address = re.search(r"HTTP status listening on http://127\.0\.0\.1:(\d+)", output)
                    if address and "AUDIT38781|listener|immediate|" in output:
                        break
                    if time.monotonic() >= deadline or server.poll() is not None:
                        raise RuntimeError(output)
                    time.sleep(0.05)
                measure(int(address[1]))
                server.communicate(b"quit\n", timeout=10)
                if server.returncode:
                    raise RuntimeError(f"Server exited with {server.returncode}")
            finally:
                if server.poll() is None:
                    server.kill()
        for key, value in records(log.read_text(encoding="utf-8", errors="replace")).items():
            print(f"AUDIT38781|{key}|{value}")


def main():
    parser = argparse.ArgumentParser()
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--rust", type=Path, metavar="BINARY")
    mode.add_argument("--port", type=int, help="Measure the running loopback fixture")
    mode.add_argument("--compare", nargs=2, type=Path, metavar=("REFERENCE", "RUST"))
    parser.add_argument("--listeners-only", action="store_true")
    args = parser.parse_args()
    if args.compare:
        return compare(args.compare, args.listeners_only)
    if args.listeners_only:
        parser.error("--listeners-only requires --compare")
    if args.rust:
        capture(args.rust)
    else:
        measure(args.port)


if __name__ == "__main__":
    raise SystemExit(main())
