import argparse
import http.client
import json
import os
import shutil
import socket
import ssl
import struct
import subprocess
import tempfile
from contextlib import ExitStack
from pathlib import Path

from mumble_permissions import frame, receive, wait_for


def connect(stack, port, player):
    name = f"[{player}] Administration Probe".encode()
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
    context.check_hostname = False
    context.verify_mode = ssl.CERT_NONE
    tcp = stack.enter_context(socket.create_connection(("127.0.0.1", port), timeout=5))
    tls = stack.enter_context(context.wrap_socket(tcp, server_hostname="localhost"))
    stream = stack.enter_context(tls.makefile("rb"))
    version = b"\x08\x84\x84\x04\x12\x10CitizenFX Client\x22\x0cCfx/Embedded"
    tls.sendall(frame(0, version) + frame(2, bytes([10, len(name)]) + name + b"\x28\x01"))
    sync = receive(stream, 5)
    if sync[0] != 8 or sync[1] >= 128:
        raise AssertionError(sync.hex())
    return tls, stream, sync[1]


def check(port, player, require_forwarding):
    with ExitStack() as stack:
        sender, _, session = connect(stack, port, player)
        listener, stream, observer = connect(stack, port, 2)
        listener.sendall(frame(7, b"\x10\x00\x1a\x0fGame Channel 42\x40\x01"))
        prefix = bytes([8, session, 16, session, 40])
        if receive(stream, 9) != bytes([8, observer, 16, observer, 40, 1]):
            raise AssertionError("Listener failed to join temporary channel 1")
        position = struct.pack("<fff", 1.5, 2.5, 3.5)
        for sequence, mode in enumerate(("mixed", "split"), 1):
            context = b"\x62\x02P" + bytes([sequence])
            listener.sendall(frame(9, context) + frame(1, b"\x9f\x10\x03\xf8\xff\xfe"))
            receive(stream, 1)
            change = b"\x28\x01"
            updates = frame(9, change + context) if mode == "mixed" else frame(9, change) + frame(9, context)
            payload = bytes([sequence, 3, 248, 255, 254]) + position
            sender.sendall(updates + frame(1, b"\x80" + payload))
            states = []
            while True:
                kind, size = struct.unpack(">HI", stream.read(6))
                body = stream.read(size)
                if kind == 9:
                    states.append(body)
                if kind == 1:
                    if body != bytes([131, session]) + payload:
                        raise AssertionError(("position mismatch", body.hex()))
                    break
            print(f"{mode}: UserState={[s.hex() for s in states]}, positioned audio matched")
            expected = [prefix + b"\x01"] if mode == "split" or require_forwarding else []
            if states != expected:
                raise AssertionError((mode, expected, states))
            sender.sendall(frame(9, b"\x28\x00"))
            if receive(stream, 9) != prefix + b"\x00":
                raise AssertionError("Missing return to root")


def run(root, binary, driver, require_forwarding):
    with socket.socket() as reservation:
        reservation.bind(("127.0.0.1", 0))
        port = reservation.getsockname()[1]
    address = f"127.0.0.1:{port}"
    shutil.copyfile(os.environ["FX_ONESYNC_DICTIONARY"], root / "dictionary.bin")
    (root / "resources").mkdir()
    (root / "server.toml").write_text(
        f"bind = '{address}'\nlocal_game = true\nlocal_onesync = true\nonesync_dictionary = 'dictionary.bin'\nlocal_voice = true\nmax_clients = 2\n"
    )
    log = root / "server.log"
    env = dict(os.environ, FX_ADMIN_STEPS=str(root), FX_ADMIN_TCP=address, FX_ADMIN_UDP=address,
               FX_PEER_STATS_ADDRESS=address)

    def two_players():
        conn = http.client.HTTPConnection(address, timeout=3)
        try:
            conn.request("GET", "/players.json")
            return len(json.load(conn.getresponse())) == 2
        finally:
            conn.close()

    def peer(test):
        return subprocess.Popen([driver, "--ignored", "--exact", test], cwd=root, env=env)

    with log.open("wb") as output, subprocess.Popen(
        [binary, "server.toml"], cwd=root, stdin=subprocess.PIPE, stdout=output, stderr=output
    ) as server:
        try:
            wait_for(server, lambda: f"UDP discovery listening on {address}" in log.read_text(errors="replace"))
            with peer("drives_public_status_comparison_peer") as first:
                try:
                    joined = root / "joined"
                    player = wait_for(first, lambda: joined.exists() and joined.read_text())
                    with peer("drives_peer_statistics_comparison_peer") as second:
                        wait_for(second, two_players)
                        check(port, int(player), require_forwarding)
                    if second.returncode:
                        raise RuntimeError("Second peer failed")
                finally:
                    (root / "drop").touch()
            if first.returncode:
                raise RuntimeError("First peer failed")
        finally:
            if server.poll() is None:
                try:
                    server.communicate(b"quit verification\n", timeout=10)
                except subprocess.TimeoutExpired:
                    server.kill()
                    raise
    if server.returncode:
        raise RuntimeError("Server failed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Characterize Rust Mumble mixed and split UserState delivery")
    parser.add_argument("server", type=Path)
    parser.add_argument("peer", type=Path, help="Compiled server_administration integration test")
    parser.add_argument("--require-forwarding", action="store_true",
                        help="Require a public channel delta even for a mixed UserState")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as directory:
        run(Path(directory), args.server.resolve(), args.peer.resolve(), args.require_forwarding)
