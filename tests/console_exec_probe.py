import subprocess
import sys
import tempfile
import time
from pathlib import Path


def run(binary, directory):
    root = directory / "server"
    resource = root / "resources" / "probe"
    resource.mkdir(parents=True)
    (root / "server.toml").write_text("bind = '127.0.0.1:0'\nstart_resources = ['probe']\n")
    (root / "first file.cfg").write_text("set probe_marker loaded")
    (resource / "fxmanifest.lua").write_text("fx_version 'cerulean'\ngame 'gta5'\nserver_script 'server.lua'")
    (resource / "server.lua").write_text("""
RegisterCommand('probe_exec', function(_, args)
    if args[1] == 'terminal' then
        ExecuteCommand('exec outer.cfg')
        print('TERMINAL|' .. GetConvar('probe_phase', 'unset'))
        return
    end
    Citizen.SetTimeout(10, function()
        ExecuteCommand('exec outer.cfg')
        print(('PROBE|%s|%s|'):format(args[1], GetConvar('probe_phase', 'unset')))
    end)
end, false)
print(('CLI|%s|%s|%s|'):format(GetConvar('probe_empty', 'missing'),
    GetConvar('probe_plus', 'missing'), GetConvar('probe_marker', 'missing')))
""")
    (root / "outer.cfg").write_text("exec child.CFG")
    child = root / "child.CFG"
    child.write_text("set probe_phase first")
    blocked = ["../outside.cfg", "local.txt", "@probe/local.cfg"]
    for path in [directory / "outside.cfg", root / "local.txt", resource / "local.cfg"]:
        path.write_text("set probe_phase forbidden")
    log = root / "server.log"
    args = [binary, "server.toml", "+set", "probe_empty", "", "+set", "probe_plus",
            "+exec", "first file.cfg"]
    with log.open("wb") as stream, subprocess.Popen(
        args, cwd=root, stdin=subprocess.PIPE, stdout=stream, stderr=subprocess.STDOUT, text=True
    ) as server:
        def wait(marker):
            deadline = time.monotonic() + 15
            while True:
                output = log.read_text(encoding="utf-8", errors="replace")
                if marker in output:
                    return output
                if server.poll() is not None or time.monotonic() >= deadline:
                    raise AssertionError((marker, output))
                time.sleep(0.03)

        def send(command):
            print(command, file=server.stdin, flush=True)

        try:
            wait("HTTP status listening")
            wait("CLI||+exec|loaded|")
            send("probe_exec denied")
            wait("PROBE|denied|unset|")
            wait("Access denied for command exec.")
            send("add_ace resource.probe command.exec allow")
            send("probe_exec partial")
            wait("PROBE|partial|unset|")
            wait("Access denied for command set.")
            send("add_ace resource.probe command.set allow")
            send("probe_exec allowed")
            wait("PROBE|allowed|first|")
            child.write_text("set probe_phase second")
            send("probe_exec reload")
            wait("PROBE|reload|second|")
            for name in blocked:
                send(f"exec {name}")
                wait(f"No such config file: {name}")
            child.write_text("set probe_phase terminal")
            send("remove_ace resource.probe command.exec allow")
            send("probe_exec blocked")
            wait("PROBE|blocked|second|")
            send("probe_exec terminal")
            wait("TERMINAL|terminal")
            send("quit")
            if server.wait(timeout=15) != 0:
                raise AssertionError(log.read_text())
        finally:
            if server.poll() is None:
                server.kill()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        run(Path(sys.argv[1]).resolve(strict=True), Path(temp))
