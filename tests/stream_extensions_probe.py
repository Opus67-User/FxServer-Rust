import argparse
import hashlib
import json
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools" / "benchmarks"))
from resource_performance import MANIFEST, request, running


def verify(connection, visible, excluded):
    reply = request(
        connection, "POST", "/client",
        "method=initConnect&name=Stream&guid=42&protocol=12&gameName=gta5",
    )
    headers = {"X-CitizenFX-Token": json.loads(reply)["token"]}
    config = request(connection, "POST", "/client", "method=getConfiguration&resources=probe000", headers)
    listing = json.loads(config)["resources"][0]["streamFiles"]
    if listing.keys() != visible.keys():
        raise AssertionError(listing.keys() ^ visible.keys())
    for name, data in visible.items():
        entry = listing[name]
        if entry["size"] != len(data) or entry["hash"] != hashlib.sha1(data).hexdigest():
            raise AssertionError((name, entry))
        if request(connection, "GET", "/files/probe000/" + name, headers=headers) != data:
            raise AssertionError(name)
    for path in excluded:
        connection.request("GET", "/files/probe000/" + path.name, headers=headers)
        response = connection.getresponse()
        response.read()
        if response.status != 404:
            raise AssertionError((path.name, response.status))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("--particle", type=Path, help="Local YPT sample to serve instead of synthetic bytes")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        resource = root / "resources" / "probe000"
        stream = resource / "stream"
        nested = stream / "effects"
        nested.mkdir(parents=True)
        (resource / "fxmanifest.lua").write_text(MANIFEST)
        visible = {}
        for extension in "ydd ytd ymt yft ydr ybn ycd ytyp ymap ymf ypt".split():
            name = "sample." + extension
            data = b"RSC7\xa5\0\0\0\x02\0\0\0\x03\0\0\0" + name.encode()
            if extension == "ypt" and args.particle:
                data = args.particle.read_bytes()
            visible[name] = data
            (nested / name).write_bytes(data)
        excluded = [stream / ".hidden" / "root.ytd", nested / ".hidden" / "nested.ypt", nested / "other.txt"]
        for path in excluded:
            path.parent.mkdir(exist_ok=True)
            path.write_bytes(visible["sample.ypt"])
        for run in (1, 2):
            with running(args.binary.resolve(), root, ["probe000"], "stream", workdir=root) as (_, conn, _, _):
                verify(conn, visible, excluded)
            print(f"Run {run}: {len(visible)} listings, hashes, sizes and downloads matched, {len(excluded)} excluded")


if __name__ == "__main__":
    main()
