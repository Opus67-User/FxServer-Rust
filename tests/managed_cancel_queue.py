import argparse
import hashlib
import http.client
import os
from pathlib import Path
import re
import socket
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
LUA = """
local register = SetHttpHandler
SetHttpHandler = function(handler)
    register(function(request, response)
        local cancel = request.setCancelHandler
        request.setCancelHandler = function(callback)
            cancel(function()
                ExecuteCommand('pad a b c ' .. string.rep('x', tonumber(request.path:sub(2))))
                callback()
            end)
        end
        handler(request, response)
    end)
end
"""
CS = """
using CitizenFX.Core;
using CitizenFX.Core.Native;
using System;
using System.Collections.Generic;

public class Probe : BaseScript {
    int cancelled;
    int bytes;

    public Probe() {
        API.RegisterCommand("pad", new Action<int, List<object>, string>((source, args, raw) => {
            bytes = 8 + Encoded(raw);
            foreach (var arg in args) bytes += 1 + Encoded((string)arg);
            Debug.WriteLine("PAD-" + bytes);
        }), false);
        API.SetHttpHandler(new Action<object, object>((req, res) => {
            var request = (IDictionary<string, object>)req;
            var response = (IDictionary<string, object>)res;
            if ((string)request["path"] == "/check") {
                ((CallbackDelegate)response["send"])(bytes + "," + cancelled + "," + (API.PendingCount - 1));
                return;
            }
            ((CallbackDelegate)request["setCancelHandler"])(new Action(() => cancelled++));
            Debug.WriteLine("WAIT-CANCEL");
        }));
    }

    static int Encoded(string value) {
        return Convert.ToBase64String(System.Text.Encoding.UTF8.GetBytes(value)).Length;
    }
}
"""


def build(base):
    resource = base / "resources/probe"
    resource.mkdir(parents=True)
    (resource / "fxmanifest.lua").write_text(
        "fx_version 'cerulean'\ngame 'gta5'\nserver_scripts {'probe.lua','probe.net.dll'}"
    )
    (resource / "probe.lua").write_text(LUA)
    source = base / "Probe.cs"
    source.write_text(CS)
    core = base / "CitizenFX.Core.Server.dll"
    host = base / "Host.exe"
    assembly = resource / "probe.net.dll"
    compiler = Path(os.environ["SystemRoot"]) / "Microsoft.NET/Framework64/v4.0.30319/csc.exe"
    instrumented = base / "Core.cs"
    instrumented.write_text((ROOT / "tools/managed/Core.cs").read_text(encoding="utf-8").replace(
        "private sealed class HttpCallbacks",
        "public static int PendingCount { get { return requests.Count; } }\n"
        "        private sealed class HttpCallbacks",
    ), encoding="utf-8")
    for src, out in [(instrumented, core),
                     (ROOT / "tools/managed/Host.cs", host), (source, assembly)]:
        args = [compiler, "/nologo", f"/out:{out}"]
        if out != host:
            args.append("/target:library")
        if out != core:
            args.append(f"/r:{core}")
        subprocess.run([*args, src], check=True, cwd=base)
    digest = hashlib.sha256(assembly.read_bytes()).hexdigest()
    (base / "server.toml").write_text(
        f"bind = '127.0.0.1:0'\nstart_resources = ['probe']\n"
        f"[managed]\nhost = '{host}'\n[managed.assemblies]\nprobe = '{digest}'\n"
    )


def run(binary, base, size):
    log = base / "server.log"
    with log.open("wb") as output, subprocess.Popen(
        [binary, "server.toml"], cwd=base, stdin=subprocess.PIPE,
        stdout=output, stderr=subprocess.STDOUT
    ) as server:
        def wait(pattern):
            deadline = time.monotonic() + 10
            while time.monotonic() < deadline:
                data = log.read_text(errors="replace")
                if match := re.search(pattern, data):
                    return match
                if server.poll() is not None:
                    break
                time.sleep(0.02)
            raise RuntimeError(data)

        try:
            port = int(wait(r"HTTP status listening on http://127\.0\.0\.1:(\d+)")[1])
            with socket.create_connection(("127.0.0.1", port), timeout=3) as client:
                client.sendall(f"POST /probe/{size} HTTP/1.0\r\nContent-Length: 4\r\n\r\nx".encode())
                wait("WAIT-CANCEL")
            wait("PAD-")
            for _ in range(5):
                connection = http.client.HTTPConnection("127.0.0.1", port, timeout=3)
                try:
                    connection.request("GET", "/probe/check")
                    response = connection.getresponse()
                    result = response.read().decode()
                    if response.status != 200:
                        raise RuntimeError(response.status, result, log.read_text(errors="replace"))
                finally:
                    connection.close()
                time.sleep(0.05)
            return result
        finally:
            if server.poll() is None:
                try:
                    server.communicate(b"quit\n", timeout=5)
                except subprocess.TimeoutExpired:
                    server.kill()
                    server.wait()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("--expect-drop", action="store_true",
                        help="Verify the known lost cancellation on cf5cccb95")
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    with tempfile.TemporaryDirectory() as directory:
        base = Path(directory)
        build(base)
        for size, expected in [(24558, 65528), (24561, 65536)]:
            result = run(binary, base, size)
            print("bytes,cancellations,pending =", result)
            counts = "0,1" if args.expect_drop and expected == 65536 else "1,0"
            if result != f"{expected},{counts}":
                raise SystemExit(f"expected {expected},{counts}")
