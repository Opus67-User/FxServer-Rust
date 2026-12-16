import json
import os
import socket
import subprocess
import sys
import tempfile
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path


class Receiver(BaseHTTPRequestHandler):
    def do_POST(self):
        self.server.payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b"{}")

    def log_message(self, *args):
        pass


def run(binary):
    address = ("127.0.0.1", 0)
    with (
        tempfile.TemporaryDirectory() as directory,
        HTTPServer(address, Receiver) as http,
        socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as udp,
    ):
        udp.bind(address)
        udp.settimeout(10)
        http.timeout = 10
        root = Path(directory)
        resource = root / "resources" / "privacy_probe"
        resource.mkdir(parents=True)
        (resource / "fxmanifest.lua").write_text(
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n"
        )
        (resource / "probe.lua").write_text("""
RegisterCommand('force_private', function()
    assert(FlagServerAsPrivate(true) == false)
end, false)
RegisterCommand('clear_private', function()
    assert(Citizen.InvokeNative(0x13b6855d, false) == false)
end, false)
""")
        (root / "probe.cfg").write_text(
            "endpoint_add_tcp 127.0.0.1:0\nendpoint_add_udp 127.0.0.1:0\n"
            'set sv_master1 ""\n'
            f"set sv_master2 http://127.0.0.1:{http.server_port}/master\n"
            f"set sv_master3 127.0.0.1:{udp.getsockname()[1]}\n"
            "ensure privacy_probe\n"
        )
        env = {key: os.environ[key] for key in ("SystemRoot", "TEMP", "TMP", "PATH") if key in os.environ}
        env.update(CFX_LISTING_TOKEN="fixture", NO_PROXY="127.0.0.1")
        with subprocess.Popen(
            [binary, "+exec", "probe.cfg"], cwd=root, env=env,
            stdin=subprocess.PIPE, text=True,
        ) as process:
            try:
                for step in ("startup", "force_private", "clear_private"):
                    if step != "startup":
                        print(step, file=process.stdin, flush=True)
                    http.payload = None
                    http.handle_request()
                    if http.payload is None or http.payload["private"] is not True:
                        raise AssertionError(f"{step}: expected a private HTTP heartbeat")
                    if udp.recv(128) != b"\xff\xff\xff\xffheartbeat DarkPlaces\n":
                        raise AssertionError(f"{step}: unexpected UDP heartbeat")
                    print(f"{step}: private=true, UDP heartbeat received")
                print("quit", file=process.stdin, flush=True)
                if process.wait(timeout=10):
                    raise RuntimeError("Server exited unsuccessfully")
            finally:
                if process.poll() is None:
                    process.kill()


if __name__ == "__main__":
    run(Path(sys.argv[1]).resolve(strict=True))
