import re
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path


def challenge_reply(port, challenge):
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as udp:
        udp.connect(("127.0.0.1", port))
        udp.settimeout(0.5)
        udp.send(b"\xff\xff\xff\xffgetinfo " + challenge)
        try:
            packet = udp.recv(65535)
        except TimeoutError:
            return None
        if not packet.startswith(b"\xff\xff\xff\xffinfoResponse\n"):
            raise ValueError("Unexpected getinfo reply")
        fields = packet.split(b"\\")
        return fields[fields.index(b"challenge") + 1]


def probe(port):
    for challenge in (b"12345678", b"12345678\n", b"12345678\r\n", b"123456789"):
        replies = [challenge_reply(port, challenge) for _ in range(3)]
        print(f"{challenge!r} -> {replies!r}")
        if len(set(replies)) != 1:
            raise RuntimeError("Inconsistent discovery replies")
        if challenge_reply(port, b"control") != b"control":
            raise RuntimeError("Missing or invalid control reply")


def run(binary):
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        (root / "resources").mkdir()
        config = root / "server.toml"
        config.write_text("bind = '127.0.0.1:0'\nlocal_game = true\n")
        log = root / "startup.log"
        with log.open("wb") as output, subprocess.Popen(
            [binary.resolve(), config], cwd=root, stdout=output, stderr=output,
            stdin=subprocess.PIPE
        ) as server:
            try:
                deadline = time.monotonic() + 10
                while time.monotonic() < deadline and server.poll() is None:
                    match = re.search(
                        rb"UDP discovery listening on 127\.0\.0\.1:(\d+)\r?\n",
                        log.read_bytes(),
                    )
                    if match:
                        return probe(int(match[1]))
                    time.sleep(0.05)
                raise RuntimeError(f"UDP startup failed, exit code {server.poll()}")
            finally:
                if server.poll() is None:
                    server.terminate()


if __name__ == "__main__":
    run(Path(sys.argv[1]))
