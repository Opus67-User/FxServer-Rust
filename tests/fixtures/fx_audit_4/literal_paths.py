import argparse
from pathlib import Path
import subprocess
import tempfile


def create_resource(resources):
    probe = resources / "literal_paths"
    probe.mkdir(parents=True)
    (probe / "Dir").mkdir()
    (probe / "fxmanifest.lua").write_text(
        "fx_version 'cerulean'\ngame 'gta5'\n"
        "server_scripts {'Dir/Main.lua', 'dir/Main.lua', "
        "'Dir/main.lua', 'dir/main.lua', 'control.lua'}\n"
    )
    (probe / "Dir/Main.lua").write_text(
        "print('PATH4|' .. debug.getinfo(1, 'S').source)\n"
    )
    (probe / "control.lua").write_text("print('PATH4|CONTROL')\n")


def check_windows_rust(server):
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        create_resource(root / "resources")
        (root / "server.toml").write_text("bind = '127.0.0.1:0'\n")
        (root / "server.cfg").write_text("ensure literal_paths\n")
        result = subprocess.run(
            [server.resolve(), "server.toml", "+exec", "server.cfg"],
            cwd=root,
            input=b"quit\n",
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            timeout=30,
        )
        log = result.stdout.decode(errors="replace")
        print(log)
        result.check_returncode()
        markers = [line.partition("PATH4|")[2] for line in log.splitlines() if "PATH4|" in line]
        if markers != ["@@literal_paths/Dir/Main.lua", "@@literal_paths/dir/Main.lua", "CONTROL"]:
            raise RuntimeError(f"Unexpected script selection: {markers}")
        for entry in ("Dir/main.lua", "dir/main.lua"):
            if log.count(f'"{entry}": no files matched') != 1:
                raise RuntimeError(f"Expected one unmatched declaration for {entry}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--rust", type=Path, help="Check a Windows Rust executable")
    mode.add_argument("--resources", type=Path, help="Create the same resource for stock FXServer")
    args = parser.parse_args()
    if args.rust:
        check_windows_rust(args.rust)
    else:
        create_resource(args.resources)
