import argparse
import getpass
import json
import os
from pathlib import Path
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
from urllib.error import HTTPError, URLError
from urllib.parse import quote, urlencode
from urllib.request import ProxyHandler, Request, build_opener

from build_escrow import PROJECT, check_artifact


HTTP = build_opener(ProxyHandler({}))


def require(condition, reason):
    if not condition:
        raise RuntimeError(reason)


def copy_checked(source, destination):
    def validate(directory, names):
        for name in names:
            path = Path(directory) / name
            if path.is_symlink() or path.is_junction():
                raise ValueError("Linked paths are not supported in a private test copy")
        return []

    require(not source.is_junction() and not source.is_symlink(), "Invalid test source")
    shutil.copytree(source, destination, ignore=validate)


def prepare_hud(args, resources):
    dependencies, node = args.hud_dependencies
    copy_checked(dependencies / "cfxlua-require", resources / "require")
    copy_checked(dependencies / "ox_lib", resources / "ox_lib")
    shutil.copyfile(node, resources.parent / "node.exe")
    for name in ("lua_probe", "lua_negative", "lua_verify", "rust_verify"):
        copy_checked(PROJECT / "tests/fixtures/escrow_lua" / name, resources / name)


def prepare(args, root, port):
    if args.txadmin_child:
        binary = args.binary.resolve(strict=True)
        require(binary == args.artifact / "FXServer.exe" and binary.parent.name == "txRuntime",
                "Use the installed txRuntime/FXServer.exe child")
        require((args.artifact / "rust-resources/monitor/fxmanifest.lua").is_file(),
                "Start the dashboard once to install its monitor")
    else:
        binary = root / "bin" / "fxserver-rust.exe"
        binary.parent.mkdir()
        for path in [*args.artifact.glob("*.dll"), args.artifact / "components.json"]:
            shutil.copyfile(path, binary.parent / path.name)
        copy_checked(args.artifact / "citizen", binary.parent / "citizen")
        require(not any(binary.parent.rglob("*.exe")), "Unexpected executable in Cfx data")
        shutil.copyfile(args.binary, binary)
    resources = root / "resources"
    resources.mkdir()
    copy_checked(args.resource, resources / args.resource.name)
    copy_checked(PROJECT / "tests/fixtures/escrow_ped", resources / "escrow_ped")
    invalid = ["invalid_marker", "invalid_without_dependency"]
    for name in invalid:
        path = resources / name
        path.mkdir()
        (path / ".fxap").write_bytes(b"invalid fixture")
        manifest = "fx_version 'cerulean'\ngame 'gta5'\n"
        if name == invalid[0]:
            manifest += "dependency '/assetpacks'\n"
        (path / "fxmanifest.lua").write_text(manifest, encoding="utf-8")
    config = f"bind = '127.0.0.1:{port}'\nresources_dir = 'resources'\nlocal_game = true\n"
    if args.dictionary:
        shutil.copyfile(args.dictionary, root / "dictionary.bin")
        config += (
            "local_onesync = true\nlocal_onesync_big = true\n"
            "local_onesync_extended_ids = true\nlocal_onesync_population = false\n"
            "onesync_dictionary = 'dictionary.bin'\n"
        )
    startup = ""
    if args.hud_dependencies:
        prepare_hud(args, resources)
        config += (
            f"node_executable = {json.dumps(str(root / 'node.exe'))}\n"
            "escrow_lua_resources = ['require', 'ox_lib', 'tuff-hud', 'lua_probe', 'lua_negative', 'lua_verify']\n"
        )
        startup = "ensure lua_probe\nensure lua_negative\nensure require\nensure ox_lib\n"
    (root / "server.toml").write_text(config, encoding="utf-8")
    (root / "server.cfg").write_text(
        "sv_maxclients 2\nsv_registerMulticastDns false\n"
        f'ensure invalid_marker\nensure invalid_without_dependency\n{startup}ensure "{args.resource.name}"\n'
        "ensure escrow_ped\n", encoding="utf-8",
    )
    return binary


def request(base, fields):
    query = Request(base + "/client", data=urlencode(fields).encode())
    with HTTP.open(query, timeout=50) as result:
        return json.load(result)


def check_access(base, mount):
    unsigned = request(base, {
        "method": "initConnect", "name": "Unsigned", "guid": "22114155", "protocol": "12",
        "gameName": "gta5", "gameBuild": "3889",
    })
    require(unsigned.get("error") == "No authentication ticket was specified.",
            "Unsigned connection was not rejected by Cfx")
    require("error" in request(base, {"method": "getConfiguration"}),
            "Anonymous client configuration was not refused")
    for name in ("resource.rpf", "server/main.lua" if mount == "tuff-hud" else "walter.ydd", ".fxap"):
        try:
            with HTTP.open(f"{base}/files/{quote(mount)}/{name}", timeout=3):
                raise RuntimeError("Unexpected anonymous file response")
        except HTTPError as error:
            expected = 404 if "/" in name else 403
            require(error.code == expected, f"Unexpected anonymous status {error.code} for {name}")


def wait_resources(process, base, resource, active, timeout):
    deadline = time.monotonic() + timeout
    while process.poll() is None and time.monotonic() < deadline:
        try:
            with HTTP.open(base + "/info.json", timeout=1) as response:
                data = response.read()
        except (URLError, TimeoutError):
            time.sleep(0.2)
            continue
        info = json.loads(data)
        names = info["resources"]
        require("invalid_marker" not in names and "invalid_without_dependency" not in names,
                "Invalid marker started")
        if (resource in names) == active and "escrow_ped" in names:
            require(info["vars"].get("sv_lan") == "false", "LAN admission still enabled")
            require(info["vars"].get("sv_licenseKeyToken"), "Missing Cfx public metadata")
            return data
        time.sleep(0.2)
    raise RuntimeError("Cfx startup or resource transition did not complete")


def run(args, root, secret):
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    binary = prepare(args, root, port)
    name = args.resource.name
    base = f"http://127.0.0.1:{port}"
    env = {k: v for k, v in os.environ.items() if k.upper() in {
        "WINDIR", "SYSTEMROOT", "SYSTEMDRIVE", "USERPROFILE", "APPDATA",
        "LOCALAPPDATA", "PROGRAMFILES", "PROGRAMDATA",
    }}
    env.update(TEMP=str(root), TMP=str(root), CFX_BENCH_LICENSE_KEY=secret)
    startup = ["+set", "txAdminServerMode", "true"] if args.txadmin_child else ["--cfx-escrow", "server.toml"]
    process = subprocess.Popen(
        [binary, *startup, "+exec", "server.cfg"],
        cwd=root, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT, creationflags=subprocess.CREATE_NO_WINDOW,
    )
    env.clear()
    observed = threading.Event()
    result = threading.Event()
    disconnected = threading.Event()
    checks = ""
    leaked = threading.Event()
    rejected = 0
    lua_result = threading.Event()
    lua_failure = threading.Event()

    def read_output():
        nonlocal rejected, checks
        for line in process.stdout:
            if secret.encode() in line:
                leaked.set()
            if b"ESCROW_CHECK private" in line:
                observed.set()
            if b"ESCROW_CHECK exports" in line:
                lua_result.set()
            if b"lua_negative" in line and b"Cfx reported a Lua script loading error" in line:
                lua_failure.set()
            if b"ESCROW_CHECK disconnected" in line:
                disconnected.set()
            report = re.search(rb"ESCROW_CHECK result ([01]{12})\b", line)
            if report:
                checks = report[1].decode("ascii")
                result.set()
            if b"Cfx rejected the protected package" in line:
                rejected += 1

    def command(text):
        process.stdin.write(text.encode() + b"\n")
        process.stdin.flush()

    def verify_lua():
        if not args.hud_dependencies:
            return
        time.sleep(1)
        lua_result.clear()
        command("ensure lua_verify")
        wait_resources(process, base, "lua_verify", True, 8)
        command("ensure rust_verify")
        require(lua_result.wait(8), "Rust could not call the protected HUD export")
        command("stop rust_verify")
        command("stop lua_verify")
        wait_resources(process, base, "lua_verify", False, 8)
        print("PASS shared Lua, timer, ox_lib and protected GetStress from native and Rust resources")

    reader = threading.Thread(target=read_output, daemon=True)
    reader.start()
    try:
        info = wait_resources(process, base, name, True, 90)
        require(secret.encode() not in info and observed.wait(3), "License privacy check failed")
        if args.txadmin_child:
            require("monitor" in json.loads(info)["resources"], "Dashboard monitor did not start")
            print("PASS automatic Escrow and dashboard monitor without an Escrow argument")
        require(rejected == 2, "Both invalid packages must be refused")
        if args.hud_dependencies:
            require(lua_failure.wait(2) and "lua_negative" not in json.loads(info)["resources"],
                    "The deliberately broken script was not rejected")
        check_access(base, name.replace(" ", "_"))
        verify_lua()
        command(f'stop "{name}"')
        wait_resources(process, base, name, False, 8)
        command(f'ensure "{name}"')
        wait_resources(process, base, name, True, 20)
        verify_lua()
        print("PASS signed admission required, anonymous access denied, stop and restart", flush=True)
        for attempt in range(2 if args.reconnect else int(args.client)):
            if attempt:
                print("Disconnect the test client for the resource restart", flush=True)
                require(disconnected.wait(90), "No playerDropped event for the first session")
                command(f'stop "{name}"')
                wait_resources(process, base, name, False, 8)
                command(f'ensure "{name}"')
                wait_resources(process, base, name, True, 20)
                result.clear()
            print(f"Connect a signed FiveM 3889 test client with F8: connect 127.0.0.1:{port}", flush=True)
            until = time.monotonic() + 180
            while process.poll() is None and time.monotonic() < until:
                if result.wait(0.5):
                    break
            require(result.is_set(), "The client did not report the ped checks")
            require(checks == "111111111111", f"Client checks failed ({checks})")
            print("PASS 12 client checks including player model, visible clone and cleanup", flush=True)
    finally:
        if process.poll() is None:
            try:
                command("quit")
                process.wait(timeout=12)
            except (OSError, subprocess.TimeoutExpired):
                process.kill()
                process.wait()
        reader.join(4)
        require(not leaked.is_set(), "Registration key appeared in the server output")
        require(not any(root.glob("fx-resource-*")), "Resource staging directory was left behind")
    require(process.returncode == 0, "Rust host did not exit cleanly")
    print("PASS no key in the inspected output, normal exit and scratch cleanup")


def main():
    parser = argparse.ArgumentParser(description="Test local Windows Cfx Asset Escrow on Rust")
    parser.add_argument("artifact", type=Path)
    parser.add_argument("binary", type=Path)
    parser.add_argument("resource", type=Path, help="Local entitled ped or tuff-hud directory")
    parser.add_argument("--hud-dependencies", type=Path, nargs=2, metavar=("RESOURCES", "NODE"),
                        help="Test tuff-hud with cfxlua-require, ox_lib and a trusted node.exe")
    parser.add_argument("--txadmin-child", action="store_true",
                        help="Exercise the installed Rust game child with txAdmin arguments in a temporary profile")
    parser.add_argument("--client", action="store_true", help="Wait for a live walter model check")
    parser.add_argument("--reconnect", action="store_true", help="Check two live sessions across a resource restart")
    parser.add_argument("--dictionary", type=Path, help="Enable OneSync using this dictionary")
    args = parser.parse_args()
    if args.hud_dependencies:
        require(args.resource.name == "tuff-hud" and args.dictionary and not (args.client or args.reconnect),
                "The HUD test requires tuff-hud and --dictionary without the ped client flags")
    require(sys.platform == "win32" and sys.version_info >= (3, 12), "Use Windows Python 3.12+")
    args.artifact = args.artifact.resolve(strict=True)
    require(re.fullmatch(r"[a-zA-Z0-9_-][a-zA-Z0-9_. -]{0,127}", args.resource.name),
            "Unsupported resource name")
    require((args.resource / ".fxap").is_file(), "Expected an entitled .fxap resource")
    check_artifact(args.artifact)
    secret = os.environ.pop("CFX_BENCH_LICENSE_KEY", None)
    if not secret:
        require(sys.stdin.isatty(), "Set CFX_BENCH_LICENSE_KEY for the local test")
        secret = getpass.getpass("Local Cfx registration key (hidden): ")
    require(bool(secret), "Missing local registration key")
    with tempfile.TemporaryDirectory(prefix="rust-escrow-") as directory:
        run(args, Path(directory), secret)


if __name__ == "__main__":
    try:
        main()
    except (OSError, RuntimeError, ValueError) as error:
        sys.exit(f"Escrow check failed. {error}")
