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


def probe(server, port, expected, portable=False):
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline and server.poll() is None:
        try:
            info = json.loads(request(port, "/info.json"))
            break
        except ConnectionRefusedError:
            time.sleep(0.1)
    else:
        raise RuntimeError("Server did not start")

    resources = info["resources"]
    started = expected | {"setup_probe"} | ({"monitor"} if portable else set())
    if resources[:1] != ["hardcap"] or sorted(resources[1:]) != sorted(started):
        raise RuntimeError(f"Unexpected resources {info['resources']}")
    status = json.loads(request(port, "/dynamic.json"))
    if (status["gametype"], status["sv_maxclients"]) != ("Freeroam", "32") or not status["mapname"]:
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

    def admit(guid):
        body = f"method=initConnect&name=Setup{guid}&guid={guid}&protocol=12&gameName=gta5&gameBuild=3889"
        return json.loads(request(port, "/client", body))

    admission = admit(1)
    if admission.get("onesync") is not True or admission.get("maxClients") != 32:
        raise RuntimeError("Local OneSync admission failed")
    headers = {"X-CitizenFX-Token": admission["token"]}
    config = json.loads(request(port, "/client", "method=getConfiguration", headers))
    packages = config["resources"]
    required = expected | {"rust_client"}
    if sorted(item["name"] for item in packages) != sorted(required):
        raise RuntimeError(f"Unexpected packages {[item['name'] for item in packages]}")
    for item in packages:
        name = item["name"]
        data = request(port, f"/files/{name}/resource.rpf", headers=headers)
        if not data.startswith(b"RPF2") or hashlib.sha1(data).hexdigest() != item["files"]["resource.rpf"]:
            raise RuntimeError(f"Invalid archive for {name}")
        if name == "rust_client" and not all(marker in data for marker in (b"GetFinalRenderedCamCoord", b"rust_client:camera")):
            raise RuntimeError("Missing camera script in rust_client")
    for guid in range(2, 33):
        if not admit(guid).get("token"):
            raise RuntimeError(f"Local slot {guid} unavailable")
    if admit(33).get("error") != "The local game server is full.":
        raise RuntimeError("Expected the 33rd pending admission to be refused")
    print(f"{', '.join(sorted(started))} running with {status['gametype']} status")
    print(f"UDP, OneSync admission, 32-slot capacity and {len(packages)} resource archives passed")


def main():
    parser = argparse.ArgumentParser(description="Check a fresh Windows server-data installation in a temporary directory.")
    parser.add_argument("installation", type=Path)
    parser.add_argument("--fog-of-war", action="store_true", help="Enable the installed fog-of-war.bin")
    args = parser.parse_args()
    source = args.installation.resolve()
    with tempfile.TemporaryDirectory(prefix="FX Server ") as directory:
        root = Path(directory)
        for file in ("fxserver-rust.exe", "server.toml", "server.cfg", "run.cmd", "onesync-dictionary.bin"):
            shutil.copyfile(source / file, root / file)
        shutil.copytree(source / "resources", root / "resources")
        portable = (source / "txAdmin.cmd").is_file()
        if portable:
            if (source / "system_resources").is_dir():
                shutil.copytree(source / "system_resources", root / "system_resources")
            for name in ("portable-setup.exe", "FXServer.exe", "node.exe"):
                if (source / name).is_file():
                    shutil.copyfile(source / name, root / name)
            shutil.copyfile(source / "vcruntime140.dll", root / "vcruntime140.dll")
        cfg = root / "server.cfg"
        configuration = cfg.read_text(encoding="utf-8")
        if args.fog_of_war:
            collision = source / "fog-of-war.bin"
            if not collision.is_file() or collision.is_symlink():
                parser.error(f"Expected a regular file at {collision}")
            for file in (collision, source / "fog-of-war-props.bin"):
                if file.is_file():
                    try:
                        os.link(file, root / file.name)
                    except OSError:
                        shutil.copyfile(file, root / file.name)
            configuration += "\nset sv_enableFogOfWar true\n"
        expected = {line.split()[1] for line in configuration.splitlines() if line.startswith("ensure ")}
        use_chat = "chat" in expected
        script = 'print("SETUP_HARDCAP_STATE=" .. GetResourceState("hardcap"))\n'
        if use_chat:
            script += """
AddEventHandler("chatMessage", function(player, author, message)
    print(("SETUP_CHAT %d %s %s"):format(player, author, message))
end)
"""
        check = root / "resources/setup_probe"
        check.mkdir()
        (check / "fxmanifest.lua").write_text("fx_version 'cerulean'\ngame 'gta5'\nserver_only 'yes'\nserver_script 'server.lua'\n")
        (check / "server.lua").write_text(script)
        configuration += "\nensure setup_probe\n"
        chat = Path("citizen/system_resources/chat")
        if (source / chat).is_dir():
            shutil.copytree(source / chat, root / chat)
        with socket.socket() as tcp, socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as udp:
            tcp.bind(("127.0.0.1", 0))
            port = tcp.getsockname()[1]
            udp.bind(("127.0.0.1", port))
        endpoint = f"127.0.0.1:{port}"
        cfg.write_text(configuration.replace("127.0.0.1:30120", endpoint).replace("0.0.0.0:30120", endpoint), encoding="utf-8")
        env = {k: v for k, v in os.environ.items() if not k.upper().startswith("CFX_")}
        with subprocess.Popen(
            ["cmd.exe", "/d", "/c", r".\run.cmd"], cwd=root, env=env,
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
            creationflags=subprocess.CREATE_NO_WINDOW,
        ) as server:
            try:
                probe(server, port, expected, portable)
            finally:
                commands = b"say setup-message\r\n" if use_chat else b""
                output, _ = server.communicate(commands + b"quit setup-check\r\n", timeout=15)
                print(output.decode(errors="replace").strip())
            if b"SETUP_HARDCAP_STATE=missing" not in output:
                raise RuntimeError("Unexpected hardcap resource state")
            if use_chat and output.count(b"SETUP_CHAT 0 console setup-message") != 1:
                raise RuntimeError("Expected one console chat event")
            if server.returncode or b"Quitting: setup-check" not in output:
                raise RuntimeError("Server did not shut down cleanly")


if __name__ == "__main__":
    main()
