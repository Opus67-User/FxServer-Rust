from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import select
import socket
import threading
import time


ORIGINS = {"cfx-downloads.akamaized.net:443", "raw.githubusercontent.com:443", "nodejs.org:443"}


class DownloadTunnel(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_CONNECT(self):
        if self.path not in ORIGINS:
            self.send_error(403)
            return
        try:
            with socket.create_connection((self.path.split(":")[0], 443), timeout=15) as remote:
                self.send_response_only(200)
                self.end_headers()
                self.connection.settimeout(15)
                sockets = [self.connection, remote]
                while ready := select.select(sockets, [], [], 30)[0]:
                    for source in ready:
                        chunk = source.recv(65536)
                        if not chunk:
                            return
                        if source is remote:
                            self.server.pace(len(chunk))
                            self.connection.sendall(chunk)
                            with self.server.lock:
                                self.server.received += len(chunk)
                        else:
                            remote.sendall(chunk)
        except (ConnectionError, TimeoutError):
            return


class SetupLink(ThreadingHTTPServer):
    def __init__(self, mib_s):
        super().__init__(("127.0.0.1", 0), DownloadTunnel)
        self.rate = mib_s * 1024**2
        self.received = 0
        self.deadline = 0
        self.lock = threading.Lock()

    def pace(self, size):
        if self.rate:
            with self.lock:
                self.deadline = max(self.deadline, time.monotonic()) + size / self.rate
                due = self.deadline
            time.sleep(max(0, due - time.monotonic()))


@contextmanager
def download_link(mib_s):
    with SetupLink(mib_s) as link:
        thread = threading.Thread(target=link.serve_forever, args=(0.1,))
        thread.start()
        try:
            yield link
        finally:
            link.shutdown()
            thread.join()
