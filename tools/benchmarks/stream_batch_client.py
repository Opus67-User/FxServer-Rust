import argparse
import hashlib
import json
from contextlib import ExitStack, closing
from http.client import HTTPConnection
from statistics import median
from time import perf_counter
from urllib.parse import quote, urlencode

from stream_pack_benchmark import request_bytes


def prepare(connection, names):
    session = request_bytes(connection, "POST", "/client",
                            "method=initConnect&name=Perf&guid=42&protocol=12&gameName=gta5")
    headers = {"X-CitizenFX-Token": json.loads(session)["token"]}
    body = urlencode({"method": "getConfiguration", "resources": ";".join(names)})
    resources = json.loads(request_bytes(connection, "POST", "/client", body, headers))["resources"]
    if sorted(item["name"] for item in resources) != sorted(names):
        raise ValueError("Unexpected configuration resource list")
    batches = {"archives": [], "streams": []}
    for item in sorted(resources, key=lambda resource: resource["name"]):
        prefix = "/files/" + quote(item["name"], safe="") + "/"
        batches["archives"].append((prefix + "resource.rpf", item["files"]["resource.rpf"], None))
        streams = item["streamFiles"]
        if len(streams) < 3:
            raise ValueError(f"Expected at least three streams for {item['name']}")
        for name in sorted(streams)[:3]:
            entry = streams[name]
            batches["streams"].append((prefix + quote(name, safe=""), entry["hash"], entry["size"]))
    return headers, batches


def download(connection, headers, files):
    elapsed = 0
    total = 0
    for url, digest, size in files:
        start = perf_counter()
        data = request_bytes(connection, "GET", url, headers=headers)
        elapsed += perf_counter() - start
        if (size is not None and len(data) != size) or hashlib.sha1(data).hexdigest() != digest:
            raise ValueError(f"Download mismatch for {url}")
        total += len(data)
    return total, elapsed * 1000


def main():
    parser = argparse.ArgumentParser(description="Run on a separate load machine against dedicated local_game test servers. Timings exclude SHA-1 checks.")
    parser.add_argument("servers", nargs="+", metavar="HOST:PORT")
    parser.add_argument("--resources", nargs="+", required=True)
    parser.add_argument("--passes", type=int, default=60)
    parser.add_argument("--warmups", type=int, default=2)
    args = parser.parse_args()
    if args.passes < 1 or args.warmups < 0:
        parser.error("Expected positive passes and nonnegative warmups")
    if len(set(args.resources)) != len(args.resources) or len(set(args.servers)) != len(args.servers):
        parser.error("Specify each server and resource only once")

    with ExitStack() as stack:
        clients = {}
        batches = None
        for server in args.servers:
            connection = stack.enter_context(closing(HTTPConnection(server, timeout=60)))
            headers, selected = prepare(connection, args.resources)
            if batches is not None and batches != selected:
                raise ValueError("Selected files differ between servers")
            batches = selected
            clients[server] = connection, headers
        samples = {server: {kind: [] for kind in batches} for server in clients}
        for index in range(-args.warmups, args.passes):
            for server in reversed(clients) if index % 2 else clients:
                for kind, files in batches.items():
                    total, elapsed = download(*clients[server], files)
                    if index >= 0:
                        samples[server][kind].append(elapsed)
                    print(json.dumps(dict(server=server, batch=kind, index=index, warmup=index < 0,
                                          files=len(files), bytes=total, ms=elapsed)), flush=True)
        for server, results in samples.items():
            print(json.dumps(dict(server=server, median_ms={k: median(v) for k, v in results.items()})))


if __name__ == "__main__":
    main()
