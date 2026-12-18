import argparse
from http.client import HTTPConnection
import json
import os
from pathlib import Path
import secrets
import signal
import socket
import subprocess
import sys
import tempfile
import time

import bcrypt


def reserve_port():
    listener = socket.socket()
    listener.bind(("127.0.0.1", 0))
    return listener


def wait_for(process, start, port, path, timeout=20):
    while process.poll() is None and time.monotonic() - start < timeout:
        connection = HTTPConnection("127.0.0.1", port, timeout=0.015)
        try:
            try:
                connection.connect()
            except TimeoutError:
                continue
            if connection.sock.getsockname() == connection.sock.getpeername():
                continue
            connection.sock.settimeout(2)
            connection.request("GET", path)
            response = connection.getresponse()
            body = response.read()
            if response.status == 200:
                return round((time.monotonic() - start) * 1000), body
        except ConnectionRefusedError:
            time.sleep(0.015)
        finally:
            connection.close()
    raise RuntimeError(f"No HTTP 200 from {path} within {timeout} seconds, exit code {process.poll()}")


def prepare_profile(root, runtime, dictionary, game_port):
    data = root / "txData"
    server = root / "server"
    (server / "resources").mkdir(parents=True)
    (data / "default").mkdir(parents=True)
    password = bcrypt.hashpw(secrets.token_bytes(32), bcrypt.gensalt()).decode()
    (data / "admins.json").write_text(json.dumps([{
        "$schema": 1, "name": "SyntheticAdmin", "master": True, "password_hash": password,
        "providers": {}, "permissions": [],
    }]))
    (data / "default/config.json").write_text(json.dumps({
        "version": 2, "general": {"serverName": "RustCheck"},
        "server": {"dataPath": str(server), "autoStart": True},
    }))
    (server / "server.toml").write_text(
        'local_game=true\nlocal_onesync=true\nstart_resources=["monitor"]\n'
        f'onesync_dictionary={json.dumps(str(dictionary))}\n'
        f'system_resources_dir={json.dumps(str(runtime / "rust-resources"))}\n'
    )
    (server / "server.cfg").write_text(
        f'endpoint_add_tcp "127.0.0.1:{game_port}"\nendpoint_add_udp "127.0.0.1:{game_port}"\n'
        'sv_hostname "RustCheck"\nsv_maxclients 8\nset sv_lan 1\n'
    )


def prepare_catalog(server):
    from resource_catalog import write_catalog

    probe = write_catalog(server, "lists")
    (probe / "last.lua").write_text("""
assert(seen == 1 and GetNumResources() >= 512)
assert(GetNumResourceMetadata('probe511', 'server_script') == 2)
assert(GetResourceMetadata('probe511', 'server_script', 0) == 'first.lua')
assert(GetResourceMetadata('probe511', 'server_script', 1) == 'last.lua')
SetResourceKvpIntNoSync('p_b', 1)
SetResourceKvpIntNoSync('p_a', 2)
local old = StartFindKvp('p_')
SetResourceKvpIntNoSync('p_b', 3)
assert(GetResourceKvpInt('p_b') == 3)
local same = StartFindKvp('p_')
DeleteResourceKvpNoSync('p_a')
local current = StartFindKvp('p_')
for _, handle in ipairs({old, same}) do
    assert(FindKvp(handle) == 'p_a' and FindKvp(handle) == 'p_b' and FindKvp(handle) == nil)
    EndFindKvp(handle)
end
assert(FindKvp(current) == 'p_b' and FindKvp(current) == nil)
EndFindKvp(current)
assert(SaveResourceFile(GetCurrentResourceName(), 'verified.txt', 'ok', 2) == 1)
""", encoding="utf-8")
    with (server / "server.cfg").open("a", encoding="utf-8") as config:
        config.write("ensure probe000\n")
    return probe / "verified.txt"


def measure(args, root, *, verify=None, catalog=False):
    runtime = args.runtime.resolve(strict=True)
    host = root / "opt/cfx-server"
    host.mkdir(parents=True)
    (host / "citizen").symlink_to(runtime / "citizen")
    (host / "FXServer").symlink_to(args.game.resolve(strict=True))
    loader = host / "ld-musl-x86_64.so.1"
    loader.write_text(
        '#!/bin/sh\nset -eu\n[ "$1" = "--library-path" ] && [ "$3" = "--" ] || exit 1\n'
        'shift 3\nexec "$@"\n'
    )
    loader.chmod(0o700)
    with reserve_port() as panel, reserve_port() as game:
        panel_port = panel.getsockname()[1]
        game_port = game.getsockname()[1]
        prepare_profile(root, runtime, args.dictionary.resolve(strict=True), game_port)
    marker = prepare_catalog(root / "server") if catalog else None
    env = dict(PATH=os.environ["PATH"], HOME=str(root), FXSERVER_PRIVATE_PANEL="1",
               TXHOST_DATA_PATH=str(root / "txData"), TXHOST_TXA_PORT=str(panel_port), TXHOST_INTERFACE="127.0.0.1")
    with tempfile.TemporaryFile() as log:
        start = time.monotonic()
        process = subprocess.Popen(
            [args.node, str(args.wrapper.resolve(strict=True))], cwd=host, env=env,
            stdin=subprocess.PIPE, stdout=log, stderr=subprocess.STDOUT, start_new_session=True,
        )
        try:
            panel_ms, html = wait_for(process, start, panel_port, "/")
            game_ms, info = wait_for(process, start, game_port, "/info.json")
            status = json.loads(info)
            if b"txAdmin" not in html or "monitor" not in status["resources"]:
                raise RuntimeError("Unexpected panel or missing monitor")
            if marker is not None and (not marker.is_file() or marker.read_bytes() != b"ok"):
                raise RuntimeError("The manifest order or KVP probe did not complete")
            version = status["vars"]["txAdmin-version"]
            if verify:
                verify(status, panel_port)
            time.sleep(0.5)
            if process.poll() is not None:
                raise RuntimeError("txAdmin exited after startup")
        finally:
            process.terminate()
            try:
                process.wait(timeout=6)
            except subprocess.TimeoutExpired:
                pass
            try:
                os.killpg(process.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            process.wait()
            process.stdin.close()
        log.seek(0)
        output = log.read()
        if any(marker in output for marker in (b"unhandledRejection", b"Resource load error", b"Error:")):
            raise RuntimeError("The dashboard or game reported an error")
    return {"txAdmin": version, "panel_ms": panel_ms, "game_ms": game_ms}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Time a trusted, prepared private txAdmin runtime on Linux")
    parser.add_argument("runtime", type=Path)
    parser.add_argument("game", type=Path)
    parser.add_argument("dictionary", type=Path)
    parser.add_argument("--wrapper", type=Path, default=Path(__file__).resolve().parents[2] / "src/portable/monitor.cjs")
    parser.add_argument("--node", default="node")
    parser.add_argument("--catalog", action="store_true", help="Discover 512 list manifests and check Lua order and KVP")
    args = parser.parse_args()
    if sys.platform != "linux":
        parser.error("Use portable_startup.ps1 for the Windows launcher")
    with tempfile.TemporaryDirectory() as directory:
        print(json.dumps(measure(args, Path(directory), catalog=args.catalog)))
