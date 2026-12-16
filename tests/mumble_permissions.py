import argparse
import os
import re
import socket
import ssl
import struct
import subprocess
import tempfile
import time
from pathlib import Path


def wait_for(process, read):
    deadline = time.monotonic() + 15
    while process.poll() is None and time.monotonic() < deadline:
        if result := read():
            return result
        time.sleep(0.02)
    raise RuntimeError(f"Fixture did not become ready, exit code {process.poll()}")


def frame(kind, body):
    return struct.pack(">HI", kind, len(body)) + body


def receive(stream, target):
    for _ in range(64):
        kind, length = struct.unpack(">HI", stream.read(6))
        body = stream.read(length)
        if kind == 4 or len(body) != length:
            raise RuntimeError(f"Rejected or incomplete Mumble frame {kind}")
        if kind == target:
            return body
    raise RuntimeError(f"Missing Mumble frame {target}")


def check_permissions(port, player):
    username = f"[{int(player)}] Administration Probe".encode()
    version = b"\x08\x84\x84\x04\x12\x10CitizenFX Client\x22\x0cCfx/Embedded"
    auth = bytes([10, len(username)]) + username + b"\x28\x01"
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
    context.check_hostname = False
    context.verify_mode = ssl.CERT_NONE
    with socket.create_connection(("127.0.0.1", port), timeout=5) as tcp:
        with context.wrap_socket(tcp, server_hostname="localhost") as tls, tls.makefile("rb") as stream:
            tls.sendall(frame(0, version) + frame(2, auth))
            receive(stream, 5)
            regular = b"\x10\x8e\x1a"
            for query, expected in [
                (b"", regular),
                (b"\x08\x00\x18\x00", b"\x08\x00" + regular + b"\x18\x00"),
                (b"\x08\x2a\x10\x00\x18\x01", b"\x08\x2a" + regular + b"\x18\x01"),
                (b"\x08\x2a\x10\xff\xff\xff\xff\x0f", b"\x08\x2a" + regular),
            ]:
                tls.sendall(frame(20, query))
                reply = receive(stream, 20)
                if reply != expected:
                    raise AssertionError((query.hex(), expected.hex(), reply.hex()))
                print(f"PermissionQuery {query.hex() or 'empty'} -> {reply.hex()}")


def run(root, binary, driver):
    (root / "resources").mkdir()
    (root / "server.toml").write_text(
        "bind = '127.0.0.1:0'\nlocal_game = true\nlocal_voice = true\nmax_clients = 2\n"
    )
    log = root / "server.log"

    def endpoints():
        output = log.read_text(errors="replace")
        tcp = re.search(r"HTTP status listening on http://127\.0\.0\.1:(\d+)", output)
        udp = re.search(r"UDP discovery listening on 127\.0\.0\.1:(\d+)", output)
        if tcp and udp:
            return int(tcp[1]), int(udp[1])

    with log.open("wb") as output, subprocess.Popen(
        [binary, "server.toml"], cwd=root, stdin=subprocess.PIPE, stdout=output, stderr=output
    ) as server:
        try:
            tcp, udp = wait_for(server, endpoints)
            env = dict(os.environ, FX_ADMIN_STEPS=str(root), FX_ADMIN_TCP=f"127.0.0.1:{tcp}",
                       FX_ADMIN_UDP=f"127.0.0.1:{udp}")
            joined = root / "joined"
            with subprocess.Popen(
                [driver, "--ignored", "--exact", "drives_public_status_comparison_peer"],
                cwd=root, env=env
            ) as peer:
                try:
                    player = wait_for(peer, lambda: joined.exists() and joined.read_text())
                    check_permissions(tcp, player)
                finally:
                    (root / "drop").touch()
            if peer.returncode:
                raise RuntimeError("ENet fixture failed")
        finally:
            if server.poll() is None:
                try:
                    server.communicate(b"quit verification\n", timeout=10)
                except subprocess.TimeoutExpired:
                    server.kill()
                    raise
    if server.returncode:
        raise RuntimeError("Server exited unsuccessfully")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Check regular Mumble permissions over loopback TLS")
    parser.add_argument("server", type=Path)
    parser.add_argument("peer", type=Path, help="Compiled server_administration integration test")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as directory:
        run(Path(directory), args.server.resolve(), args.peer.resolve())
