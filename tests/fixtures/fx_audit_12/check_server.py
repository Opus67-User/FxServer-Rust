import hashlib
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time


def prepare(root):
    fixture = Path(__file__).resolve().parent
    managed = fixture.parents[2] / "tools" / "managed"
    compiler = Path(os.environ["SystemRoot"]) / "Microsoft.NET/Framework64/v4.0.30319/csc.exe"
    resource = root / "resources" / "audit12"
    resource.mkdir(parents=True)
    core = root / "CitizenFX.Core.Server.dll"
    host = root / "Host.exe"
    probe = resource / "Probe.net.dll"
    for source, output in (
        (managed / "Core.cs", core),
        (managed / "Host.cs", host),
        (fixture / "Probe.cs", probe),
    ):
        options = ["/target:library"] if output != host else []
        if output != core:
            options.append(f"/r:{core}")
        subprocess.run(
            [compiler, "/nologo", *options, f"/out:{output}", source],
            cwd=root, check=True, timeout=60,
        )
    (resource / "fxmanifest.lua").write_text(
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'Probe.net.dll'\nserver_script 'start.lua'\n"
    )
    (resource / "start.lua").write_text("print('audit12 started')")
    digest = hashlib.sha256(probe.read_bytes()).hexdigest()
    (root / "server.toml").write_text(
        "bind='127.0.0.1:0'\nstart_resources=['audit12']\n[managed]\n"
        f"host='{host}'\nassemblies={{audit12='{digest}'}}\n", encoding="utf-8"
    )


def check(binary, root):
    log = root / "server.log"
    with log.open("wb") as output, subprocess.Popen(
        [binary, "server.toml"], cwd=root, stdin=subprocess.PIPE,
        stdout=output, stderr=subprocess.STDOUT, text=True,
    ) as server:
        def send(command):
            print(command, file=server.stdin, flush=True)

        def wait_for(marker, count=1):
            deadline = time.monotonic() + 30
            while time.monotonic() < deadline and server.poll() is None:
                if log.read_bytes().count(marker.encode()) >= count:
                    return
                time.sleep(0.05)
            raise AssertionError(f"Missing {marker}\n{log.read_text(errors='replace')}")

        expected = []
        try:
            wait_for("HTTP status listening on")
            wait_for("audit12 started")
            send("add_ace group.audit12 command.lock12 deny")
            for phase in ("before", "after"):
                if phase == "after":
                    send("restart audit12")
                    wait_for("audit12 started", 2)
                send("add_principal system.console group.audit12")
                send(f"lock12 denied_{phase}")
                send(f"open12 {phase}")
                wait_for(f"event {phase}")
                send("remove_principal system.console group.audit12")
                send(f"lock12 allowed_{phase}")
                wait_for(f"locked allowed_{phase}")
                expected.extend([
                    f"open 0 open12 {phase}", f"event {phase}", f"private {phase}",
                    f"static12 {phase}", f"locked allowed_{phase}",
                ])
            send("quit")
            if server.wait(timeout=15):
                raise AssertionError(log.read_text(errors="replace"))
        finally:
            if server.poll() is None:
                server.kill()
    result = log.read_text(errors="replace")
    if result.count("audit12 started") != 2 or result.count("Access denied for command lock12.") != 2:
        raise AssertionError(result)
    if any(result.count(marker) != 1 for marker in expected) or "locked denied_" in result:
        raise AssertionError(result)
    if result.count("tick12") != 2:
        raise AssertionError(result)
    print("Matched two starts, twelve callbacks and two restricted command denials")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        prepare(root)
        check(Path(sys.argv[1]).resolve(strict=True), root)
