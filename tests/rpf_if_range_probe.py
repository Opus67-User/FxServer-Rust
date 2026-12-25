import argparse
import hashlib
import json
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools" / "benchmarks"))
from resource_performance import MANIFEST, request, running


def probe(connection, headers, name, digest):
    tag = f'"{digest}"'
    stale = '"' + ("1" if digest[0] == "0" else "0") + digest[1:] + '"'
    byte_range = {"Range": "bytes=4090-4127"}
    cases = [
        ("full", {}),
        ("range", byte_range),
        ("matching", byte_range | {"If-Range": tag}),
        ("stale", byte_range | {"If-Range": stale}),
    ]
    differences = 0
    for case, extra in cases:
        connection.request("GET", f"/files/{name}/resource.rpf", headers=headers | extra)
        with connection.getresponse() as response:
            data = response.read()
            etag = response.getheader("ETag")
            status = response.status
            span = response.getheader("Content-Range")
        if case == "full":
            full = data
            validator = etag
            if validator != tag and (name != "rust_client" or validator is not None):
                raise AssertionError((name, validator, tag))
            if len(full) < 4128 or hashlib.sha1(full).hexdigest() != digest:
                raise AssertionError(f"{name} archive differs from getConfiguration")
        partial = case == "range" or (case == "matching" and validator == tag)
        if etag != validator or status != (206 if partial else 200):
            raise AssertionError((name, case, status, etag))
        if partial:
            expected = full[4090:4128]
            expected_span = f"bytes 4090-4127/{len(full)}"
        else:
            expected = full
            expected_span = None
        if data != expected or span != expected_span:
            raise AssertionError((name, case, status, len(data), span))
        if status != (206 if case in ("range", "matching") else 200) or etag != tag:
            differences += 1
        print(f"{name} {case} HTTP {status} ETag={etag} bytes={len(data)} exact")
    return differences


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("--require-advertised-etag", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        resource = root / "resources" / "probe000"
        resource.mkdir(parents=True)
        (resource / "fxmanifest.lua").write_text(MANIFEST + "file 'data.bin'\n")
        (resource / "data.bin").write_bytes(bytes(range(256)) * 32)
        with running(args.binary.resolve(), root, ["probe000"], "archive", workdir=root) as (_, conn, _, _):
            reply = request(conn, "POST", "/client", "method=initConnect&name=Rpf&guid=42&protocol=12&gameName=gta5")
            headers = {"X-CitizenFX-Token": json.loads(reply)["token"]}
            config = request(conn, "POST", "/client", "method=getConfiguration", headers)
            hashes = {item["name"]: item["files"]["resource.rpf"] for item in json.loads(config)["resources"]}
            differences = sum(probe(conn, headers, name, hashes[name]) for name in ("rust_client", "probe000"))
    print(f"{differences}/8 responses differ from advertised-hash ETag expectations")
    if args.require_advertised_etag and differences:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
