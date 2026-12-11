import argparse
import base64
import json
import os
from pathlib import Path
import socket
import struct
import subprocess
import tempfile
import time
import urllib.request
import zlib


def png(size, shade):
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))

    header = struct.pack(">IIBBBBB", size, size, 8, 0, 0, 0, 0)
    pixels = (bytes([0]) + bytes([shade]) * size) * size
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(pixels)) + chunk(b"IEND", b"")


def probe(binary, stock, commands, expected):
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as directory:
        root = Path(directory)
        (root / "resources").mkdir()
        for name, data in {"a.png": png(96, 7), "b.png": png(96, 31), "small.png": png(95, 7), "text": b"text"}.items():
            (root / name).write_bytes(data)
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        cfg = root / "probe.cfg"
        settings = f'endpoint_add_tcp "127.0.0.1:{port}"\nendpoint_add_udp "127.0.0.1:{port}"\n'
        if stock:
            settings += f'set sv_licenseKey "{os.environ["CFX_BENCH_LICENSE_KEY"]}"\nsv_lan true\nsv_master1 ""\nsv_registerMulticastDns false\n'
        cfg.write_text(settings + "".join(f"load_server_icon {name}\n" for name in commands), encoding="utf-8")
        env = os.environ.copy()
        env.pop("CFX_BENCH_LICENSE_KEY", None)
        try:
            proc = subprocess.Popen([binary, "+exec", cfg.name], cwd=root, env=env, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            try:
                deadline = time.monotonic() + 30
                while proc.poll() is None and time.monotonic() < deadline:
                    try:
                        with urllib.request.urlopen(f"http://127.0.0.1:{port}/info.json", timeout=1) as response:
                            info = json.load(response)
                    except OSError:
                        time.sleep(0.1)
                        continue
                    if stock and "38781" not in info["server"]:
                        raise RuntimeError("unexpected stock build")
                    if expected is None:
                        if "icon" not in info:
                            return
                    elif info.get("icon") == base64.b64encode((root / expected).read_bytes()).decode():
                        return
                    time.sleep(0.2)
                raise RuntimeError(f"status mismatch for {commands}")
            finally:
                if proc.poll() is None:
                    proc.stdin.write(b"quit\n")
                    proc.stdin.flush()
                    try:
                        proc.wait(timeout=3)
                    except subprocess.TimeoutExpired:
                        proc.kill()
                        proc.wait()
        finally:
            cfg.unlink(missing_ok=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("runtime", choices=["stock", "rust"])
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    for commands, expected in [
        ([], None),
        (["a.png"], "a.png"),
        (["a.png", "b.png"], "b.png"),
        (["a.png", "missing.png"], "a.png"),
        (["a.png", "small.png"], "a.png"),
        (["a.png", "text"], "a.png"),
    ]:
        probe(args.binary.resolve(), args.runtime == "stock", commands, expected)
        print(f"{args.runtime} {' '.join(commands) or 'default'} -> {expected}", flush=True)
