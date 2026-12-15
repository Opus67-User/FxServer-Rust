import argparse
import hashlib
import http.client
import json
import queue
import re
import subprocess
import tempfile
import threading
import time
from pathlib import Path
from urllib.parse import quote, urlencode


EXTENSIONS = {".ydd", ".ytd", ".ymt", ".yft", ".ydr", ".ybn", ".ycd", ".ytyp", ".ymap", ".ymf"}
LISTENING = re.compile(rb"HTTP status listening on http://127\.0\.0\.1:(\d+)")


def sources(root, resources):
    result = {}
    for resource in resources:
        files = {}
        for path in sorted((root / resource / "stream").rglob("*"), key=lambda p: p.parts):
            if path.suffix.lower() in EXTENSIONS and path.is_file():
                files.setdefault(path.name, path)
        result[resource] = files
    return result


def request_bytes(connection, method, path, body=None, headers=None):
    connection.request(method, path, body, headers or {})
    response = connection.getresponse()
    content = response.read()
    if response.status != 200:
        raise RuntimeError(f"{path} returned {response.status}")
    return content


def split_download(connection, url, headers, size, digest):
    if size < 2:
        return request_bytes(connection, "GET", url, headers=headers)
    split = size // 2
    data = bytearray()
    for start, end in [(0, split - 1), (split, size - 1)]:
        request = dict(headers, Range=f"bytes={start}-{end}", **{"If-Range": f'"{digest}"'})
        connection.request("GET", url, headers=request)
        response = connection.getresponse()
        if response.status != 206 or response.getheader("Content-Range") != f"bytes {start}-{end}/{size}":
            raise RuntimeError(f"Bad partial response for {url}")
        part = response.read()
        if len(part) != end - start + 1 or response.getheader("ETag") != f'"{digest}"':
            raise RuntimeError(f"Invalid resumed data for {url}")
        data.extend(part)
    return data


def trial(binary, directory, root, files, verify, startup_timeout=600, ranges=False):
    config = directory / "server.toml"
    config.write_text(
        'bind="127.0.0.1:0"\nlocal_game=true\nresources_dir='
        + json.dumps(root.as_posix()) + "\nstart_resources=" + json.dumps(list(files)),
        encoding="utf-8",
    )
    listening = queue.Queue()
    start = time.perf_counter()
    with subprocess.Popen(
        [binary, config], cwd=directory, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
    ) as server:
        def read_output():
            for line in server.stdout:
                match = LISTENING.search(line)
                if match:
                    listening.put(int(match[1]))
            listening.put(None)

        reader = threading.Thread(target=read_output, daemon=True)
        reader.start()
        connection = None
        try:
            try:
                port = listening.get(timeout=startup_timeout)
            except queue.Empty:
                return {"startup_failed": True, "timeout": True, "elapsed_s": time.perf_counter() - start}
            if port is None:
                return {"startup_failed": True, "exit": server.wait(), "elapsed_s": time.perf_counter() - start}
            connection = http.client.HTTPConnection("127.0.0.1", port, timeout=60)
            active = json.loads(request_bytes(connection, "GET", "/info.json"))["resources"]
            ready = time.perf_counter() - start
            if not set(files).issubset(active):
                raise RuntimeError(f"Missing resources: {set(files).difference(active)}")
            session = json.loads(request_bytes(connection, "POST", "/client",
                                      "method=initConnect&name=Perf&guid=42&protocol=12&gameName=gta5"))
            headers = {"X-CitizenFX-Token": session["token"]}
            request = urlencode({"method": "getConfiguration", "resources": ";".join(files)})
            advertised = json.loads(request_bytes(connection, "POST", "/client", request, headers))["resources"]
            if {r["name"] for r in advertised} != files.keys():
                raise RuntimeError("Unexpected configuration resource list")
            total = count = checked = 0
            transfer = 0.0
            for resource in advertised:
                name = resource["name"]
                entries = resource["streamFiles"]
                if entries.keys() != files[name].keys():
                    raise RuntimeError(f"Unexpected streaming file list for {name}")
                count += len(entries)
                total += sum(entry["size"] for entry in entries.values())
                if verify:
                    for filename, entry in entries.items():
                        url = f"/files/{quote(name, safe='')}/{quote(filename, safe='')}"
                        before = time.perf_counter()
                        if ranges:
                            data = split_download(connection, url, headers, entry["size"], entry["hash"])
                        else:
                            data = request_bytes(connection, "GET", url, headers=headers)
                        transfer += time.perf_counter() - before
                        with files[name][filename].open("rb") as source:
                            digest = hashlib.file_digest(source, "sha1").hexdigest()
                        if len(data) != entry["size"] or hashlib.sha1(data).hexdigest() != digest or entry["hash"] != digest:
                            raise RuntimeError(f"Download mismatch for {name}/{filename}")
                        checked += 1
            return dict(ready_s=ready, files=count, bytes=total, verified=checked, download_s=transfer)
        finally:
            if connection:
                connection.close()
            try:
                if server.poll() is None:
                    server.stdin.write(b"quit\n")
                    server.stdin.flush()
                    server.wait(timeout=10)
            except (OSError, subprocess.TimeoutExpired):
                server.kill()
            server.wait()
            reader.join()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("resource_root", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("binaries", type=Path, nargs="+")
    parser.add_argument("--resources", nargs="+", required=True)
    parser.add_argument("--trials", type=int, default=3)
    parser.add_argument("--startup-timeout", type=int, default=600,
                        help="seconds to wait for the HTTP listener (default: 600)")
    parser.add_argument("--verify", action="store_true")
    parser.add_argument("--ranges", action="store_true", help="Verify resumed downloads in two authenticated requests")
    args = parser.parse_args()
    args.verify |= args.ranges
    if args.startup_timeout <= 0 or args.trials <= 0:
        parser.error("--startup-timeout and --trials must be positive")
    root = args.resource_root.resolve(strict=True)
    binaries = [p.resolve(strict=True) for p in args.binaries]
    files = sources(root, args.resources)
    rows = []
    for run in range(args.trials):
        for binary in binaries if run % 2 == 0 else reversed(binaries):
            with tempfile.TemporaryDirectory() as temp:
                for stage in ("cold", "warm"):
                    row = trial(binary, Path(temp), root, files, args.verify and run == 0 and stage == "warm", args.startup_timeout, args.ranges)
                    row.update(build=binary.stem, trial=run + 1, stage=stage)
                    print(json.dumps(row), flush=True)
                    rows.append(row)
                    args.output.write_text(json.dumps(rows, indent=2), encoding="utf-8")
                    if row.get("startup_failed"):
                        break


if __name__ == "__main__":
    main()
