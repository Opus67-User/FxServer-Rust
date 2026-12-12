import argparse
import hashlib
import http.client
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import tempfile
import time


def request(port, path, body=None, headers=None):
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
    try:
        connection.request("POST" if body else "GET", path, body, headers or {})
        response = connection.getresponse()
        data = response.read()
        if response.status != 200:
            raise RuntimeError(f"{path} returned {response.status}")
        return data
    finally:
        connection.close()


def probe(server, port, chat):
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline and server.poll() is None:
        try:
            info = json.loads(request(port, "/info.json"))
            break
        except ConnectionRefusedError:
            time.sleep(0.1)
    else:
        raise RuntimeError("Server did not start")

    expected = {"mapmanager", "spawnmanager", "baseevents", "basic-gamemode", "fivem-map-hipster", "example"}
    if chat:
        expected.add("chat")
    if not expected.issubset(info["resources"]) or "rust_spawn" in info["resources"]:
        raise RuntimeError(f"Unexpected resources {info['resources']}")
    status = json.loads(request(port, "/dynamic.json"))
    if (status["gametype"], status["mapname"], status["sv_maxclients"]) != ("Freeroam", "fivem-map-hipster", "32"):
        raise RuntimeError(f"Unexpected map or capacity {status}")
    if json.loads(request(port, "/players.json")) != []:
        raise RuntimeError("Expected an empty roster")
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as udp:
        udp.settimeout(5)
        udp.connect(("127.0.0.1", port))
        udp.send(b"\xff\xff\xff\xffgetinfo setup")
        reply = udp.recv(4096)
        if not reply.startswith(b"\xff\xff\xff\xffinfoResponse\n") or b"\\challenge\\setup\\" not in reply:
            raise RuntimeError("Unexpected UDP discovery reply")

    admission = json.loads(request(port, "/client", "method=initConnect&name=Setup&guid=42&protocol=12&gameName=gta5&gameBuild=3889"))
    if admission.get("onesync") is not True or admission.get("maxClients") != 32:
        raise RuntimeError("Local OneSync admission failed")
    headers = {"X-CitizenFX-Token": admission["token"]}
    config = json.loads(request(port, "/client", "method=getConfiguration", headers))
    packages = config["resources"]
    if {item["name"] for item in packages} != expected:
        raise RuntimeError(f"Unexpected packages {[item['name'] for item in packages]}")
    for item in packages:
        name = item["name"]
        data = request(port, f"/files/{name}/resource.rpf", headers=headers)
        if not data.startswith(b"RPF2") or hashlib.sha1(data).hexdigest() != item["files"]["resource.rpf"]:
            raise RuntimeError(f"Invalid archive for {name}")
    print(f"Freeroam, status, UDP, OneSync admission and {len(packages)} resource archives passed")


def main():
    parser = argparse.ArgumentParser(description="Check a fresh Windows server-data installation in a temporary directory.")
    parser.add_argument("installation", type=Path)
    source = parser.parse_args().installation.resolve()
    with tempfile.TemporaryDirectory(prefix="FX Server ") as directory:
        root = Path(directory)
        for file in ("fxserver-rust.exe", "server.toml", "server.cfg", "run.cmd", "onesync-dictionary.bin"):
            shutil.copyfile(source / file, root / file)
        shutil.copytree(source / "resources", root / "resources")
        chat = Path("citizen/system_resources/chat")
        if (source / chat).is_dir():
            shutil.copytree(source / chat, root / chat)
        with socket.socket() as tcp, socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as udp:
            tcp.bind(("127.0.0.1", 0))
            port = tcp.getsockname()[1]
            udp.bind(("127.0.0.1", port))
        cfg = root / "server.cfg"
        cfg.write_text(cfg.read_text(encoding="utf-8").replace("127.0.0.1:30120", f"127.0.0.1:{port}"), encoding="utf-8")
        env = {k: v for k, v in os.environ.items() if not k.upper().startswith("CFX_")}
        with subprocess.Popen(
            ["cmd.exe", "/d", "/c", "run.cmd"], cwd=root, env=env,
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
            creationflags=subprocess.CREATE_NO_WINDOW,
        ) as server:
            try:
                probe(server, port, "ensure chat" in cfg.read_text(encoding="utf-8").splitlines())
            finally:
                output, _ = server.communicate(b"quit setup-check\r\n", timeout=15)
                print(output.decode(errors="replace").strip())
            if server.returncode or b"Quitting: setup-check" not in output:
                raise RuntimeError("Server did not shut down cleanly")


if __name__ == "__main__":
    main()
