import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


receiver = """
const event = 'probe:rawAcross';
const record = (...args) => console.log('raw11|' + JSON.stringify(args));
setMaxRawEventListeners(1);
for (const label of ['first', 'second']) {
    addRawEventListener(event, (...args) => {
        record(label, args.length, Array.from(args[0]), args[1], source);
    });
}
on(event, (...args) => record('decoded', args.length, args[0], args[1], source));
"""

compact = [0x92, 7, 0xA3, 65, 0, 66]
wide = [0xDC, 0, 2, 0xCD, 0, 7, 0xD9, 3, 65, 0, 66]


def send(payload):
    values = ", ".join(map(str, payload))
    return f"""
local payload = string.char({values})
TriggerEventInternal('probe:rawAcross', payload, #payload)
"""


def main():
    binary = Path(sys.argv[1]).resolve(strict=True)
    node = shutil.which("node")
    if not node:
        raise RuntimeError("Node with --permission is required")
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        for resource, script, body in [
            ("receiver", "receive.js", receiver),
            ("sender", "send.lua", send(compact) + send(wide)),
        ]:
            folder = root / "resources" / resource
            folder.mkdir(parents=True)
            (folder / "fxmanifest.lua").write_text(
                "fx_version 'cerulean'\ngame 'gta5'\nnode_version '22'\n"
                f"server_script '{script}'\n",
                encoding="utf-8",
            )
            (folder / script).write_text(body, encoding="utf-8")
        (root / "server.toml").write_text(
            "bind = '127.0.0.1:0'\nstart_resources = ['receiver', 'sender']\n"
            f"node_executable = {json.dumps(node)}\n",
            encoding="utf-8",
        )
        result = subprocess.run(
            [binary, "server.toml"], cwd=root, input="quit\n", encoding="utf-8",
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=30,
        )
        if result.returncode:
            print(result.stdout)
        result.check_returncode()
        records = [
            json.loads(line.split("raw11|", 1)[1])
            for line in result.stdout.splitlines() if "raw11|" in line
        ]
        if len(records) != 6 or result.stdout.count("MaxListenersExceededWarning probe:rawAcross") != 1:
            raise RuntimeError(result.stdout)
        preserved = 0
        for offset, sent in [(0, compact), (3, wide)]:
            first, second, decoded = records[offset:offset + 3]
            received = first[2]
            if (
                first != ["first", 2, received, "", ""]
                or second != ["second", 2, received, "", ""]
                or decoded != ["decoded", 2, 7, "A\x00B", ""]
            ):
                raise RuntimeError(result.stdout)
            print(f"sent={bytes(sent).hex()} received={bytes(received).hex()}")
            preserved += received == sent
        print(f"Original payloads preserved: {preserved}/2")
        if preserved != 2:
            sys.exit("Cross-resource raw bytes changed")


if __name__ == "__main__":
    main()
