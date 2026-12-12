import argparse
import ctypes
import json
import subprocess
import tempfile
from concurrent.futures import ThreadPoolExecutor
from ctypes import wintypes
from pathlib import Path
from statistics import median


def process_cycles(pid):
    api = ctypes.WinDLL("kernel32", use_last_error=True)
    api.OpenProcess.restype = wintypes.HANDLE
    handle = wintypes.HANDLE(api.OpenProcess(0x1000, False, pid))
    if not handle:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        cycles = ctypes.c_ulonglong()
        if not api.QueryProcessCycleTime(handle, ctypes.byref(cycles)):
            raise ctypes.WinError(ctypes.get_last_error())
        return cycles.value
    finally:
        api.CloseHandle(handle)


def fixture(root, count, case):
    resource = root / "resources" / "timer"
    resource.mkdir(parents=True)
    (resource / "fxmanifest.lua").write_text(
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'test.lua'\n", encoding="utf-8"
    )
    (root / "server.toml").write_text(
        'bind="127.0.0.1:0"\nstart_resources=["timer"]\n', encoding="utf-8"
    )
    script = f"""
local timers = {{}}
local function never() error('early timer') end
local start = GetGameTimer()
for i = 1, {count} do timers[i] = SetTimeout(120000, never) end
print('TIMER_SETUP=' .. (GetGameTimer() - start))
"""
    if case == "cancel":
        script += """
local before = GetGameTimer()
for i = #timers, 1, -1 do assert(ClearTimeout(timers[i])) end
print('TIMER_CANCEL=' .. (GetGameTimer() - before))
"""
    else:
        workers = 1000 if case == "active" else 0
        script += f"""
local workers = {workers}
local resumes = 0
local function active()
    while true do
        resumes = resumes + 1
        Wait(0)
    end
end
for i = 1, workers // 2 do CreateThread(active) end
if workers > 0 then
    CreateThread(function()
        for i = 1, workers // 2 do CreateThread(active) end
    end)
end
"""
        script += """
CreateThread(function()
    Wait(200)
    local initial = resumes
    print('TIMER_READY')
    local completed = 0
    for i = 1, 200 do
        Wait(0)
        completed = completed + 1
    end
    assert(resumes - initial == workers * completed)
    print('TIMER_TICKS=' .. completed)
end)
"""
    (resource / "test.lua").write_text(script, encoding="utf-8")


def collect(process):
    result = {}
    for line in process.stdout:
        if "TIMER_SETUP=" in line:
            result["setup_ms"] = int(line.split("TIMER_SETUP=")[1])
        elif "TIMER_CANCEL=" in line:
            result["cancel_ms"] = int(line.split("TIMER_CANCEL=")[1])
            return result
        elif "TIMER_READY" in line:
            start = process_cycles(process.pid)
        elif "TIMER_TICKS=" in line:
            if int(line.split("TIMER_TICKS=")[1]) != 200:
                raise RuntimeError("Unexpected tick count")
            result["cycles"] = process_cycles(process.pid) - start
            return result
        elif "early timer" in line or "Lua thread failed" in line:
            raise RuntimeError(line)
    raise RuntimeError("Server exited without a result")


def measure(binary, count, case):
    with tempfile.TemporaryDirectory() as temporary, ThreadPoolExecutor(1) as pool:
        fixture(Path(temporary), count, case)
        with subprocess.Popen(
            [binary, "server.toml"], cwd=temporary, stdin=subprocess.PIPE,
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace",
        ) as process:
            try:
                return pool.submit(collect, process).result(timeout=30)
            finally:
                if process.poll() is None:
                    process.kill()
                    process.wait()


def main():
    parser = argparse.ArgumentParser(description="Compare two Windows release builds on Lua timer workloads")
    parser.add_argument("baseline", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    binaries = [("base", args.baseline.resolve(strict=True)), ("new", args.candidate.resolve(strict=True))]
    results = {}
    cases = (("cancel", 10000, 7), ("sleeping", 10000, 5), ("empty", 0, 3), ("active", 0, 3))
    for case, count, repeats in cases:
        samples = results[case] = {"base": [], "new": []}
        for index in range(repeats):
            for label, binary in (binaries if index % 2 == 0 else binaries[::-1]):
                samples[label].append(measure(binary, count, case))
        for label, rows in samples.items():
            print(case, label, {key: median(row[key] for row in rows) for key in rows[0]}, flush=True)
        args.output.write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
