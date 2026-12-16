import os
import subprocess
import sys
import tempfile
from http.server import HTTPServer
from pathlib import Path

from listing_privacy_probe import Receiver


CFX = "https://servers-frontend.fivem.net/api/serverlist/ingress"


class LocalReceiver(Receiver):
    def do_CONNECT(self):
        self.server.tunnel = self.path
        self.send_error(403)


def capture(binary, cfx_first):
    with tempfile.TemporaryDirectory() as directory, HTTPServer(("127.0.0.1", 0), LocalReceiver) as http:
        http.timeout = 10
        http.payload = http.tunnel = None
        local = f"http://127.0.0.1:{http.server_port}"
        masters = [local + "/master", CFX]
        if cfx_first:
            masters.reverse()
        root = Path(directory)
        (root / "resources").mkdir()
        (root / "probe.cfg").write_text(
            "endpoint_add_tcp 127.0.0.1:0\nendpoint_add_udp 127.0.0.1:0\n"
            f"set sv_master1 {masters[0]}\nset sv_master2 {masters[1]}\n"
            'set sv_master3 ""\nsv_registerMulticastDns false\n'
        )
        env = {key: os.environ[key] for key in ("SystemRoot", "TEMP", "TMP", "PATH") if key in os.environ}
        env.update(CFX_LISTING_TOKEN="fixture", NO_PROXY="127.0.0.1", https_proxy=local)
        with subprocess.Popen(
            [binary, "+exec", "probe.cfg"], cwd=root, env=env,
            stdin=subprocess.PIPE, text=True,
        ) as process:
            try:
                http.handle_request()
                http.handle_request()
                if http.tunnel != "servers-frontend.fivem.net:443" or http.payload is None:
                    raise AssertionError("Expected a local POST and a rejected Cfx CONNECT")
                print("quit", file=process.stdin, flush=True)
                if process.wait(timeout=10):
                    raise RuntimeError("Server exited unsuccessfully")
                return http.payload["private"]
            finally:
                if process.poll() is None:
                    process.kill()


if __name__ == "__main__":
    binary = Path(sys.argv[1]).resolve(strict=True)
    custom_first = capture(binary, False)
    cfx_first = capture(binary, True)
    print(f"Custom master private: custom first={custom_first}, Cfx first={cfx_first}")
    if custom_first is not True or cfx_first is not False:
        raise AssertionError("Observed listing order behavior changed")
