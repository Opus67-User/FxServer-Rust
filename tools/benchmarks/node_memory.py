import argparse
import json
import shutil
import statistics
import subprocess
import tempfile
import threading
import time
from pathlib import Path

import psutil


def fixture(root):
    names = []
    for index in range(85):
        name = f"probe_{index}"
        names.append(name)
        folder = root / "resources" / name
        folder.mkdir(parents=True)
        if index < 5:
            file = "main.js"
            script = "const sum = require('node:buffer').Buffer.from('abc').length;\n"
            if index < 2:
                script += "const table = " + json.dumps([f"item-{n:06}" for n in range(120000)]) + ";\n"
                script += "if (table[119999] !== 'item-119999') throw Error('bad table');\n"
            script += "RegisterCommand('probe" + str(index) + "', () => console.log('JS_OK_' + sum));\n"
        else:
            file = "main.lua"
            script = "local data = {}\nfor i=1,2000 do data[i] = 'temporary' .. i end\nassert(#data == 2000)\n"
            script += "RegisterCommand('lua" + str(index) + "', function() print('LUA_OK') end, false)\n"
        (folder / file).write_text(script)
        (folder / "fxmanifest.lua").write_text(f"fx_version 'cerulean'\ngame 'gta5'\nserver_script '{file}'")
    node = shutil.which("node")
    if not node:
        raise RuntimeError("Node is required")
    (root / "server.toml").write_text(
        f"bind='127.0.0.1:0'\nnode_executable='{node}'\nstart_resources={json.dumps(names)}\n"
    )


def measure(binary):
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        fixture(root)
        start = time.perf_counter()
        process = subprocess.Popen([binary, "server.toml"], cwd=root, stdin=subprocess.PIPE,
                                   stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        watchdog = threading.Timer(45, process.kill)
        watchdog.start()
        try:
            server = psutil.Process(process.pid)
            lines = []
            for line in process.stdout:
                lines.append(line)
                if b"UDP discovery listening" in line:
                    break
            startup = time.perf_counter() - start
            if len(server.children()) != 5 or b"Couldn't start" in b"".join(lines):
                raise RuntimeError(b"".join(lines)[-1500:])
            time.sleep(2)
            records = [p.memory_full_info() for p in [server, *server.children()]]
            if len(records) != 6:
                raise RuntimeError("Node worker count changed")
            commands = "".join(f"probe{i}\n" for i in range(5)) + "lua84\nquit\n"
            output = process.communicate(commands.encode(), timeout=10)[0]
            if output.count(b"JS_OK_3") != 5 or b"LUA_OK" not in output or process.returncode:
                raise RuntimeError(output[-1500:])
            return dict(startup_ms=startup * 1000, rust_uss=records[0].uss,
                        node_uss=sum(row.uss for row in records[1:]),
                        uss=sum(row.uss for row in records), rss=sum(row.rss for row in records),
                        private=sum(row.private for row in records))
        finally:
            watchdog.cancel()
            if process.poll() is None:
                process.kill()
                process.wait()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binaries", type=Path, nargs="+")
    parser.add_argument("--rounds", type=int, default=5)
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("Provide at least one round")
    results = {path.resolve(strict=True): [] for path in args.binaries}
    for index in range(args.rounds):
        for binary in (list(results) if index % 2 == 0 else list(results)[::-1]):
            row = measure(binary)
            results[binary].append(row)
            print(binary.name, json.dumps(row), flush=True)
    for binary, rows in results.items():
        print(binary.name, {key: round(statistics.median(r[key] for r in rows) /
            (1 if key == "startup_ms" else 1048576), 2) for key in rows[0]})


if __name__ == "__main__":
    main()
