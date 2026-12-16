import argparse
import json
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools" / "benchmarks"))
from resource_performance import MANIFEST, request, running


def join(connection, guid):
    body = f"method=initConnect&name=Probe{guid}&guid={guid}&protocol=12&gameName=gta5"
    return json.loads(request(connection, "POST", "/client", body))


def interrupt(connection, token, data):
    headers = {"X-CitizenFX-Token": token}
    body = "method=getConfiguration&resources=probe000"
    config = json.loads(request(connection, "POST", "/client", body, headers))
    if config["resources"][0]["streamFiles"]["sample.ytd"]["size"] != len(data):
        raise AssertionError("Unexpected stream size")
    connection.request("GET", "/files/probe000/sample.ytd", headers=headers)
    with connection.getresponse() as response:
        if response.status != 200 or response.read(4096) != data[:4096]:
            raise AssertionError("Stream did not start")
    connection.close()
    denied = join(connection, 43)
    if "token" in denied or not denied.get("error"):
        raise AssertionError("Pending join did not occupy the only slot")
    connection.close()
    time.sleep(122)
    replacement = join(connection, 43)
    if not replacement.get("token") or replacement["token"] == token:
        raise AssertionError("Expired join did not release its slot")
    print("Interrupted download: slot occupied immediately, available after 122 s")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        resource = root / "resources" / "probe000"
        stream = resource / "stream"
        stream.mkdir(parents=True)
        (resource / "fxmanifest.lua").write_text(MANIFEST)
        data = b"RSC7" + bytes(12) + bytes(range(256)) * 32768
        (stream / "sample.ytd").write_bytes(data)
        for pure, host, hook in [(0, False, False), (1, True, False), (2, False, True)]:
            config = "bind='127.0.0.1:0'\nlocal_game=true\nmax_clients=1\nstart_resources=['probe000']\n"
            if pure:
                config += (
                    f"[convars]\nsv_pureLevel='{pure}'\n"
                    f"sv_enhancedHostSupport='{int(host)}'\nsv_scriptHookAllowed='{int(hook)}'\n"
                )
            with running(args.binary.resolve(), root, ["probe000"], "stream",
                         workdir=root, toml=config) as (_, connection, _, _):
                reply = join(connection, 42)
                expected = {"pure": pure, "enhancedHostSupport": host, "sH": hook}
                for key, value in expected.items():
                    if type(reply[key]) is not type(value) or reply[key] != value:
                        raise AssertionError((key, reply[key], value))
                print(expected, flush=True)
                if pure == 2:
                    interrupt(connection, reply["token"], data)


if __name__ == "__main__":
    main()
