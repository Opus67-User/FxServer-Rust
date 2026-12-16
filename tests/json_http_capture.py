import argparse
import http.server
import json
from pathlib import Path
import subprocess
import tempfile
import threading
import time


LAYOUT = """
for _, first in ipairs({"pretty", "indent"}) do
    local second = first == "pretty" and "indent" or "pretty"
    for _, pretty in ipairs({true, false}) do
        local options = {}
        options[first] = (first == "pretty") == pretty
        options[second] = not options[first]
        local result = table.pack(json.encode({1, 2}, options))
        local bytes = result[1]:gsub(".", function(c) return ("%02x"):format(c:byte()) end)
        print(("LAYOUT|%s|%s|%s|%s|%d|%s"):format(GetCurrentResourceName(),
            first, tostring(pretty), next(options), result.n, bytes))
    end
end
"""

HTTP = """
CreateThread(function()
    for _, tag in ipairs({"default", "override", "restored"}) do
        local headers = tag == "override" and {["user-agent"] = "Probe/14"} or {}
        local result = table.pack(PerformHttpRequestAwait("http://127.0.0.1:PORT/" .. tag, "GET", "", headers))
        local err = result[4]
        local bytes = type(err) == "string" and err:gsub(".", function(c)
            return ("%02x"):format(c:byte())
        end) or tostring(err)
        print(("EMPTY404|%s|%d|%s|%s|%s|%s|%s"):format(tag, result.n,
            tostring(result[1]), type(result[2]), type(result[3]), type(err), bytes))
    end
end)
"""


class EmptyResponse(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        headers = [(k, v) for k, v in self.headers.items() if k.lower() in ("host", "user-agent", "accept", "accept-encoding", "connection", "content-length", "content-type")]
        self.server.requests.append((self.path, headers))
        self.send_response_only(404)
        self.send_header("Content-Length", "0")
        self.end_headers()


def capture(root, server, binary):
    names = [f"layout_vm_{i}" for i in range(8)]
    for name in names:
        resource = root / "resources" / name
        resource.mkdir(parents=True)
        (resource / "fxmanifest.lua").write_text(
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n"
        )
        script = LAYOUT
        if name == names[0]:
            script += HTTP.replace("PORT", str(server.server_port))
        (resource / "probe.lua").write_text(script)
    if binary is None:
        print(root / "resources")
        print("\n".join(f"ensure {name}" for name in names))
        input("Capture LAYOUT and EMPTY404 from the isolated stock console, then press Enter. ")
        return
    config = root / "server.toml"
    config.write_text(
        'bind = "127.0.0.1:0"\nresources_dir = "resources"\nstart_resources = ' + json.dumps(names)
    )
    log = root / "server.log"
    with log.open("wb") as output, subprocess.Popen(
        [binary, config], cwd=root, stdin=subprocess.DEVNULL, stdout=output, stderr=subprocess.STDOUT
    ) as process:
        try:
            deadline = time.monotonic() + 15
            while time.monotonic() < deadline:
                data = log.read_text(errors="replace")
                if data.count("LAYOUT|") == 32 and "EMPTY404|restored|" in data:
                    break
                if process.poll() is not None:
                    raise RuntimeError(data)
                time.sleep(0.05)
            else:
                raise TimeoutError(data)
        finally:
            process.terminate()
    records = set()
    for line in data.splitlines():
        if "LAYOUT|" in line or "EMPTY404|" in line:
            marker = "LAYOUT|" if "LAYOUT|" in line else "EMPTY404|"
            record = line[line.index(marker):]
            records.add(record)
            print(record)
    for name in names:
        for first in ("pretty", "indent"):
            for pretty, value in (("true", "[\n    1,\n    2\n]"), ("false", "[1,2]")):
                prefix = f"LAYOUT|{name}|{first}|{pretty}|"
                assert any(prefix + key + "|1|" + value.encode().hex() in records for key in ("pretty", "indent"))
    assert len(server.requests) == 3
    for (path, headers), tag in zip(server.requests, ("default", "override", "restored")):
        assert path == "/" + tag
        assert [v for k, v in headers if k.lower() == "accept"] == ["*/*"]
        expected = "Probe/14" if tag == "override" else "FXServer/PerformHttpRequest"
        assert [v for k, v in headers if k.lower() == "user-agent"] == [expected]
        assert f"EMPTY404|{tag}|4|404|nil|table|string|4854545020343034" in records


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--rust", type=Path)
    mode.add_argument("--manual-stock", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as directory, http.server.HTTPServer(
        ("127.0.0.1", 0), EmptyResponse
    ) as server:
        server.requests = []
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            capture(Path(directory), server, args.rust.resolve() if args.rust else None)
        finally:
            server.shutdown()
            print(server.requests)
