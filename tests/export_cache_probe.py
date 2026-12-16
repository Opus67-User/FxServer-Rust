import pathlib
import subprocess
import sys
import tempfile
import time

import psutil

PROBE = """local function lookup(owner)
    return exports[owner].probe
end
collectgarbage("collect")
local before = collectgarbage("count")
local start = GetGameTimer()
for i = 1, 10001 do
    local owner = "missing_" .. i
    local ok, err = pcall(lookup, owner)
    assert(not ok and err == "@missing_10001/probe.lua:2: No such export probe in resource " .. owner, tostring(err))
end
collectgarbage("collect")
local retained = collectgarbage("count") - before
local elapsed = GetGameTimer() - start
local ok, err = pcall(lookup, nil)
assert(not ok and err:match("table index is nil$"), tostring(err))
ok, err = pcall(lookup, 0/0)
assert(not ok and err:match("table index is NaN$"), tostring(err))
exports("probe", function(value) return value + 1 end)
assert(exports.missing_10001:probe(41) == 42)
assert(exports.missing_10001:probe(42) == 43)
print(("export-misses-ok %.3f %d"):format(retained, elapsed))
"""


def run(binary):
    with tempfile.TemporaryDirectory() as directory:
        root = pathlib.Path(directory)
        resource = root / "resources" / "missing_10001"
        resource.mkdir(parents=True)
        (resource / "fxmanifest.lua").write_text(
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n"
        )
        (resource / "probe.lua").write_text(PROBE)
        config = root / "server.toml"
        config.write_text(
            'bind = "127.0.0.1:0"\nresources_dir = "resources"\nstart_resources = ["missing_10001"]\n'
        )
        log = root / "server.log"
        with log.open("wb") as output, subprocess.Popen(
            [binary, config], cwd=root, stdin=subprocess.DEVNULL,
            stdout=output, stderr=subprocess.STDOUT
        ) as process:
            try:
                deadline = time.monotonic() + 15
                while time.monotonic() < deadline:
                    data = log.read_text(errors="replace")
                    if "export-misses-ok " in data:
                        cpu = psutil.Process(process.pid).cpu_times()
                        result = data.split("export-misses-ok ")[1].splitlines()[0]
                        return f"{result} {(cpu.user + cpu.system) * 1000:.3f}"
                    if process.poll() is not None or "No such export" in data:
                        break
                    time.sleep(0.01)
                raise AssertionError(data)
            finally:
                process.terminate()


if __name__ == "__main__":
    print("retained_KiB elapsed_ms process_cpu_ms")
    for _ in range(5):
        print(run(pathlib.Path(sys.argv[1]).resolve()))
