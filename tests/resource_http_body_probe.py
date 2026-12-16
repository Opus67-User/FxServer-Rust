import re
import select
import subprocess
import sys
import tempfile
import time
from http.client import HTTPConnection
from pathlib import Path

import psutil


SCRIPT = """
SetHttpHandler(function(request, response)
    if request.path == '/ping' then
        response.send('ok')
        return
    end
    local returned = false
    request.setDataHandler(function(data)
        response.send(tostring(returned) .. '|' .. type(data) .. '|' .. data)
    end)
    response.write('armed')
    returned = true
end)
"""


def check_body(connection, header, prefix, suffix, expected):
    connection.putrequest("POST", "/probe/data")
    connection.putheader(*header)
    connection.endheaders(prefix)
    with connection.getresponse() as response:
        assert response.status == 200 and response.read(5) == b"armed"
        if suffix:
            assert not select.select([connection.sock], [], [], 0.1)[0]
            connection.send(suffix)
        assert response.read() == b"true|string|" + expected


def measure(connection, process, count):
    sock = connection.sock
    times = []
    before = process.cpu_times()
    start = time.perf_counter()
    for _ in range(count):
        begin = time.perf_counter()
        connection.request("GET", "/probe/ping")
        with connection.getresponse() as response:
            assert response.status == 200 and response.read() == b"ok"
        assert connection.sock is sock
        times.append(time.perf_counter() - begin)
    elapsed = time.perf_counter() - start
    after = process.cpu_times()
    cpu = after.user + after.system - before.user - before.system
    print(f"{count} requests in {elapsed:.3f}s, {count / elapsed:.2f} req/s, "
          f"p99 {sorted(times)[(99 * count - 1) // 100] * 1000:.3f} ms, "
          f"CPU {cpu:.3f}s, RSS {process.memory_info().rss / 1048576:.2f} MiB",
          flush=True)


def run(root, executable):
    resource = root / "resources/probe"
    resource.mkdir(parents=True)
    (resource / "fxmanifest.lua").write_text(
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n"
    )
    (resource / "probe.lua").write_text(SCRIPT)
    (root / "server.toml").write_text("bind = '127.0.0.1:0'\nstart_resources = ['probe']\n")
    log = root / "server.log"
    with log.open("wb") as output, subprocess.Popen(
        [executable], cwd=root, stdin=subprocess.PIPE, stdout=output, stderr=output
    ) as child:
        try:
            deadline = time.monotonic() + 15
            while True:
                match = re.search(rb"HTTP status listening on http://127\.0\.0\.1:(\d+)", log.read_bytes())
                if match:
                    break
                if child.poll() is not None or time.monotonic() > deadline:
                    raise RuntimeError(log.read_text(errors="replace"))
                time.sleep(0.02)
            connection = HTTPConnection("127.0.0.1", int(match[1]), timeout=5)
            check_body(connection, ("Content-Length", "0"), b"", b"", b"")
            check_body(connection, ("Content-Length", "3"), b"a", b"\0b", b"a\0b")
            chunked = ("Transfer-Encoding", "chunked")
            check_body(connection, chunked, b"1\r\na\r\n", b"1\r\nb\r\n0\r\n\r\n", b"ab")
            check_body(connection, chunked, b"", b"0\r\n\r\n", b"")
            process = psutil.Process(child.pid)
            measure(connection, process, 20)
            measure(connection, process, 5000)
            connection.close()
        finally:
            child.kill()


if __name__ == "__main__":
    if len(sys.argv) < 2:
        sys.exit("Usage: python -B tests/resource_http_body_probe.py SERVER_EXE [SERVER_EXE ...]")
    for binary in sys.argv[1:]:
        print(binary, flush=True)
        with tempfile.TemporaryDirectory() as directory:
            run(Path(directory), Path(binary).resolve())
