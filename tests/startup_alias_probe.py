import ctypes
from ctypes import wintypes
from pathlib import Path
import re
import subprocess
import sys
import tempfile


SIZE = 950 * 1024
LIMIT = 8 * 1024 * 1024
ENDPOINTS = b"endpoint_add_tcp 127.0.0.1:0\nendpoint_add_udp 127.0.0.1:0\n"


def run(binary, root, names, error=None, blocked=False):
    config = ENDPOINTS + b"".join(
        f"probe_{index}\nexec {name}\n".encode() for index, name in enumerate(names)
    )
    (root / "root.cfg").write_bytes(config)
    if error and error.startswith(b"startup config byte limit"):
        print("expected ninth read including overflow byte", LIMIT + 1 - 8 * SIZE - len(config))
    with subprocess.Popen(
        [binary, "+exec", "root.cfg"], cwd=root, stdin=subprocess.PIPE,
        stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
    ) as child:
        try:
            output, _ = child.communicate(b"quit\n", timeout=20)
        except subprocess.TimeoutExpired:
            child.kill()
            child.wait()
            raise
        counters = (ctypes.c_ulonglong * 6)()
        if not ctypes.windll.kernel32.GetProcessIoCounters(
            wintypes.HANDLE(int(child._handle)), ctypes.byref(counters)
        ):
            raise ctypes.WinError()
    markers = re.findall(rb"No such command probe_(\w+)\.", output)
    expected = [item for i in range(len(names)) for item in (str(i).encode(), b"body")]
    if blocked:
        expected = [b"0"]
    if error:
        if child.returncode == 0 or error not in output or markers:
            raise AssertionError(output)
    elif child.returncode or markers != expected:
        raise AssertionError(output)
    print(names[-1], len(names), "read operations", counters[0], "read bytes", counters[3],
          "order", b" ".join(markers).decode() or error.decode())
    return counters[3] - len(config)


def main(binary):
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        (root / "resources").mkdir()
        body = b"probe_body\n#"
        (root / "large.cfg").write_bytes(body.ljust(SIZE, b"x"))
        aliases = ["./" * i + "large.cfg" for i in range(9)]
        single = run(binary, root, aliases[:1])
        repeated = run(binary, root, aliases[:1] * 9)
        eight = run(binary, root, aliases[:8])
        run(binary, root, aliases, b"startup config byte limit exceeded: " + aliases[-1].encode())
        (root / "large.cfg").write_bytes(body.ljust(900 * 1024, b"x"))
        run(binary, root, aliases)
        run(binary, root, ["./root.cfg"], b"cyclic exec: ./root.cfg")
        resource = root / "resources" / "inside"
        resource.mkdir()
        (resource / "fxmanifest.lua").write_text("fx_version 'cerulean'\ngame 'gta5'\n")
        (resource / "valid.cfg").write_bytes(body)
        (resource.parent / "outside.cfg").write_bytes(b"probe_escape\n")
        run(binary, root, ["@inside/valid.cfg"])
        run(binary, root, ["@inside/../outside.cfg"], blocked=True)
        print("extra bytes vs one execution", repeated - single, eight - single,
              "expected for seven additional reads", 7 * SIZE)


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve(strict=True))
