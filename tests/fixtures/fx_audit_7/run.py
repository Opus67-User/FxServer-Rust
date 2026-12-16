import shutil
import subprocess
import sys
import time
from pathlib import Path
from tempfile import TemporaryDirectory


def run(executable, root):
    names = ("ped_a", "ped_b")
    for name in names:
        folder = root / "resources" / name
        folder.mkdir(parents=True)
        (folder / "fxmanifest.lua").write_text(
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n"
        )
        shutil.copyfile(Path(__file__).with_name("probe.lua"), folder / "probe.lua")
    config = root / "server.toml"
    config.write_text("bind = '127.0.0.1:0'\nstart_resources = ['ped_a','ped_b']\n")
    log = root / "run.log"
    with log.open("wb") as output, subprocess.Popen(
        [executable, config], cwd=root, stdin=subprocess.PIPE,
        stdout=output, stderr=subprocess.STDOUT,
    ) as server:
        def wait_for(marker):
            deadline = time.monotonic() + 5
            while time.monotonic() < deadline and server.poll() is None:
                lines = log.read_text(encoding="utf-8", errors="replace").splitlines()
                if marker in lines:
                    return [line for line in lines if line.startswith("PED|")]
                time.sleep(0.025)
            raise RuntimeError(f"Missing {marker}\n{log.read_text(errors='replace')}")

        try:
            for name in names:
                wait_for(f"READY|{name}")
            expected = []
            for index, name in enumerate(names * 2):
                server.stdin.write(f"{name} {index}\n".encode())
                server.stdin.flush()
                expected.extend(
                    f"PED|{name}|{index}|{label}"
                    for label in ("custom", "named", "default")
                )
                actual = wait_for(expected[-1])
                if actual != expected:
                    raise AssertionError(actual)
            print(f"GetAllPeds across two VMs passed {len(expected)} checks")
        finally:
            server.terminate()


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        run(Path(sys.argv[1]).resolve(), Path(directory))
