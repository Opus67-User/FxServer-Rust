import argparse
from concurrent.futures import ThreadPoolExecutor, wait
import gzip
import hashlib
from http.client import HTTPConnection
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time

import psutil

from setup_link import download_link
from txadmin_startup import prepare_profile, reserve_port, wait_for


def sha256(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def parse_setup(log, workers):
    if re.findall(r"Dashboard worker limit (\d+)", log) != [str(workers)] or "[FAIL]" in log:
        raise ValueError("Unexpected setup status or worker count")
    attempts = {}
    for name, attempt, size, offset, elapsed in re.findall(
        r"\[>>\] (.+?) attempt=(\d+) written_bytes=(\d+) offset=(\d+) elapsed_ms=(\d+)", log
    ):
        records = attempts.setdefault(name, [])
        if int(attempt) != len(records) + 1:
            raise ValueError("Missing download attempt")
        records.append(dict(written_bytes=int(size), offset=int(offset), elapsed_ms=int(elapsed)))
    phases = {name: round(float(seconds) * 1000, 1)
              for name, seconds in re.findall(r"\[OK\] (.+?)  ([0-9.]+)s", log)}
    for name in ("OneSync dictionary", "Node.js runtime", "Dashboard resources", "Game host"):
        if name not in phases:
            raise ValueError(f"Missing setup phase {name}")
    for label, elapsed in re.findall(
        r"\[>>\] Verify ([^\r\n]+?)  \d+ bytes  100%  [0-9.]+ MiB/s  ([0-9.]+)s", log
    ):
        if label not in ("Cfx runtime", "cached runtime"):
            key = "Verify " + label
            phases[key] = round(phases.get(key, 0) + float(elapsed) * 1000, 1)
    completed = {key.removeprefix("Download ") for key in phases if key.startswith("Download ")}
    if attempts.keys() != completed:
        raise ValueError("The completed downloads and recorded attempts differ")
    total = re.search(r"\[OK\] Setup complete in ([0-9.]+)s", log)
    if not total:
        raise ValueError("No setup duration")
    return dict(setup_ms=round(float(total[1]) * 1000), phases_ms=phases,
                retries=sum(len(items) - 1 for items in attempts.values()), downloads=attempts)


def snapshot(process, link):
    cpu = process.cpu_times()
    disk = psutil.disk_io_counters()
    if disk is None:
        raise RuntimeError("Windows disk counters are unavailable")
    received = link.received if link else 0
    return time.monotonic(), cpu.user + cpu.system, disk.read_bytes, disk.write_bytes, received


def peaks(samples, link):
    def peak(index, scale):
        return round(max((b[index] - a[index]) * scale / (b[0] - a[0])
                         for a, b in zip(samples, samples[1:]) if b[0] - a[0] >= 0.05), 2)

    result = dict(launcher_cpu_pct=peak(1, 100), disk_read_mib_s=peak(2, 2**-20),
                  disk_write_mib_s=peak(3, 2**-20))
    if link:
        result["tls_mib_s"] = peak(4, 2**-20)
    return result


def stop(process):
    children = process.children(recursive=True) if process.is_running() else []
    for child in [process, *children]:
        try:
            child.kill()
        except psutil.NoSuchProcess:
            pass
    process.wait(timeout=10)
    if psutil.wait_procs(children, timeout=10)[1]:
        raise RuntimeError("The private benchmark server did not stop")


def observe(process, start, ports, link):
    panel, game = ports
    with ThreadPoolExecutor(2) as pool:
        dashboard = pool.submit(wait_for, process, start, panel, "/", 180)
        server = pool.submit(wait_for, process, start, game, "/info.json", 180)
        samples = [snapshot(process, link)]
        while wait([dashboard, server], timeout=0.1).not_done:
            samples.append(snapshot(process, link))
        panel_ms, html = dashboard.result()
        game_ms, info = server.result()
    status = json.loads(info)
    if b"txAdmin" not in html or sorted(status["resources"]) != ["hardcap", "monitor", "rust_client"]:
        raise ValueError("Unexpected dashboard or game response")
    time.sleep(0.5)
    if process.poll() is not None:
        raise RuntimeError("The launcher exited after startup")
    return dict(panel_ms=panel_ms, game_ms=game_ms, txadmin=status["vars"]["txAdmin-version"],
                resources=sorted(status["resources"]), peaks=peaks(samples, link))


def check_static_files(root, port):
    monitor = root / "txRuntime/citizen/system_resources/monitor"
    files = (Path(__file__).resolve().parents[1] / "portable/panel-files.txt").read_text().splitlines()
    files.remove("panel/manifest.json")
    files.extend(["panel/index.html", "panel/index-lfmle4vp.v800.js.map",
                  "web/public/css/dark.css.map", "web/public/css/dark.scss"])
    digest = hashlib.sha256()
    conn = HTTPConnection("127.0.0.1", port, timeout=10)
    try:
        for name in sorted(files):
            route = name.removeprefix("panel").removeprefix("web/public")
            original = (monitor / name).read_bytes()
            for encoding in ("identity", "gzip"):
                conn.request("GET", route, headers={"Accept-Encoding": encoding})
                response = conn.getresponse()
                body = response.read()
                if response.status != 200 or response.getheader("Content-Encoding", "identity") != encoding:
                    raise ValueError(f"Unexpected {encoding} response for {name}, HTTP {response.status}")
                if (gzip.decompress(body) if encoding == "gzip" else body) != original:
                    raise ValueError(f"Unexpected {encoding} content for {name}")
                digest.update(hashlib.sha256(body).digest())
    finally:
        conn.close()
    return dict(files=len(files), sha256=digest.hexdigest())


def launch(root, binary, ports, workers, link=None, *, check_files=False, verbose=False):
    exe = root / "FXServer.exe"
    if binary != exe:
        shutil.copyfile(binary, exe)
    env = {k: v for k, v in os.environ.items()
           if k != "CFX_BENCH_LICENSE_KEY" and not k.startswith(("TXDEV_", "TXHOST_"))}
    env.update(FXSERVER_STARTUP_PROFILE="1", FXSERVER_SETUP_WORKERS=str(workers), NO_COLOR="1")
    if verbose:
        env["TXDEV_VERBOSE"] = "true"
    if link:
        env.update(HTTPS_PROXY=f"http://127.0.0.1:{link.server_port}", NO_PROXY="localhost,127.0.0.1")
    with tempfile.TemporaryFile() as output:
        start = time.monotonic()
        process = psutil.Popen([exe, "+set", "txAdminPort", str(ports[0])], cwd=root, env=env,
                               stdin=subprocess.DEVNULL, stdout=output, stderr=subprocess.STDOUT,
                               creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            observation = observe(process, start, ports, link)
            if check_files:
                observation["assets"] = check_static_files(root, ports[0])
        finally:
            stop(process)
        output.seek(0)
        log = output.read().decode("utf-8", "replace")
    profile = re.search(r"Startup profile resources=(\d+) ((?:[a-z_]+=[0-9.]+ *)+)", log)
    ready = re.search(r"Game transport ready in ([0-9.]+)s", log)
    if not profile or not ready or "Resource load error" in log or "unhandledRejection" in log:
        raise ValueError("Missing game startup profile, failed resource or missing transport")
    timings = {key: float(value) for key, value in re.findall(r"([a-z_]+)=([0-9.]+)", profile[2])}
    if "total_ms" not in timings or int(profile[1]) == 0:
        raise ValueError("Empty game startup profile")
    setup = parse_setup(log, workers)
    if verbose:
        cache = re.search(r"Cached (\d+) static files .*? in (\d+)ms", log)
        if not cache or int(cache[1]) != 69:
            raise ValueError("Missing or incomplete txAdmin 8.1.3 static cache")
        observation["cache_ms"] = int(cache[2])
    if link:
        downloads = setup["downloads"]
        if set(downloads) != {"Cfx runtime", "OneSync dictionary", "Node.js"}:
            raise ValueError("Expected three actual downloads in a clean installation")
        if link.received < sum(a["written_bytes"] for items in downloads.values() for a in items):
            raise ValueError("Setup downloads bypassed the measured link")
        setup["tls_bytes"] = link.received
    return dict(transport_ms=round(float(ready[1]) * 1000),
                profile=dict(resources=int(profile[1]), **timings), **observation, **setup)


def profile(root):
    (root / "network-mode.txt").write_text("local")
    with reserve_port() as panel, reserve_port() as game:
        ports = panel.getsockname()[1], game.getsockname()[1]
        prepare_profile(root, root / "txRuntime", root / "onesync-dictionary.bin", ports[1])
    return ports


def install_sequence(root, case):
    ports = profile(root)
    game_config = sha256(root / "server/server.cfg")
    marker = root / "txData/benchmark.txt"
    marker.write_bytes(b"keep")
    for label, binary in case:
        if label == "upgrade":
            previous = sha256(root / "txRuntime/txAdmin.exe")
        row = launch(root, binary, ports, 3)
        if sha256(root / "server/server.cfg") != game_config or marker.read_bytes() != b"keep":
            raise ValueError("Game configuration or txData marker changed")
        if label == "upgrade":
            if (sha256(root / "txRuntime.38781/txAdmin.exe") != previous
                    or sha256(root / "txRuntime/txAdmin.exe") == previous):
                raise ValueError("The previous runtime was not backed up or replaced")
        if label.endswith("restart") and row["downloads"]:
            raise ValueError("Unexpected downloads on restart")
        yield label, row


def compare_restarts(baseline, current, rounds):
    with tempfile.TemporaryDirectory() as directory:
        servers = {}
        assets = None
        for label, binary in (("baseline", baseline), ("current", current)):
            root = Path(directory) / f"case-{len(servers)}"
            root.mkdir()
            ports = profile(root)
            row = launch(root, binary, ports, 3, check_files=True, verbose=True)
            if row["txadmin"] != "8.1.3" or (assets is not None and row["assets"] != assets):
                raise ValueError("The dashboard version or static responses differ")
            assets = row["assets"]
            servers[label] = root, ports
            yield 0, label, row
        for number in range(1, rounds + 1):
            for label in servers if number % 2 else reversed(servers):
                root, ports = servers[label]
                row = launch(root, root / "FXServer.exe", ports, 3, verbose=True)
                if row["downloads"] or row["txadmin"] != "8.1.3":
                    raise ValueError("Unexpected installation change on restart")
                yield number, label, row


def main():
    parser = argparse.ArgumentParser(description="Measure private Windows package setup through game readiness")
    parser.add_argument("output", type=Path)
    parser.add_argument("current", type=Path)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--previous", type=Path)
    mode.add_argument("--restart-baseline", type=Path, help="Compare private 8.1.3 launches in alternating order")
    mode.add_argument("--compare-workers", type=int, metavar="MIB_S",
                      help="Compare clean installs at this shared download limit and without it")
    parser.add_argument("--rounds", type=int, default=1)
    args = parser.parse_args()
    if sys.platform != "win32" or args.rounds < 1 or (args.compare_workers is not None and args.compare_workers < 1):
        parser.error("Use Windows, a positive round count and a positive download limit")
    current = args.current.resolve(strict=True)
    previous = args.previous.resolve(strict=True) if args.previous else None
    results = dict(current=sha256(current), previous=sha256(previous) if previous else None, runs=[])

    def record(number, label, row, workers, limit=None):
        link = "direct" if limit is None else f"{limit} MiB/s" if limit else "uncapped"
        cache = f", static cache {row['cache_ms']} ms" if "cache_ms" in row else ""
        print(f"Round {number} {label} with {workers} workers ({link}), txAdmin {row['txadmin']}, "
              f"setup {row['setup_ms']} ms{cache}, panel {row['panel_ms']} ms, game {row['game_ms']} ms", flush=True)
        results["runs"].append(dict(round=number, case=label, workers=workers, limit_mib_s=limit, **row))
        args.output.write_text(json.dumps(results, indent=2) + "\n")

    if args.restart_baseline:
        baseline = args.restart_baseline.resolve(strict=True)
        results["baseline"] = sha256(baseline)
        for number, label, row in compare_restarts(baseline, current, args.rounds):
            record(number, label, row, 3)
        return
    for i in range(args.rounds):
        if args.compare_workers:
            trials = [(rate, count) for rate in (args.compare_workers, 0) for count in (2, 3)]
            for limit, workers in reversed(trials) if i % 2 else trials:
                with tempfile.TemporaryDirectory() as directory, download_link(limit) as link:
                    root = Path(directory)
                    row = launch(root, current, profile(root), workers, link)
                    record(i + 1, "fresh", row, workers, limit)
            continue
        cases = [[("fresh", current), ("restart", current)]]
        if previous:
            cases.append([("previous", previous), ("previous-restart", previous), ("upgrade", current)])
        for case in reversed(cases) if i % 2 else cases:
            with tempfile.TemporaryDirectory() as directory:
                for label, row in install_sequence(Path(directory), case):
                    record(i + 1, label, row, 3)


if __name__ == "__main__":
    main()
