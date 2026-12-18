import errno
import socket
import unittest
from unittest.mock import patch

from tools.benchmarks import server_benchmark


class BenchmarkConnectionTests(unittest.TestCase):
    def test_loopback_reconnects_with_io_timeout_and_nodelay(self):
        with socket.socket() as listener:
            listener.bind(("127.0.0.1", 0))
            listener.listen()
            listener.settimeout(2)
            for legacy in (False, True):
                client = server_benchmark.loopback_http(listener.getsockname()[1], 2, legacy)
                for _ in range(2):
                    try:
                        client.connect()
                        with listener.accept()[0] as peer:
                            self.assertEqual(client.sock.gettimeout(), 2)
                            self.assertTrue(client.sock.getsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY))
                            client.send(b"ping")
                            peer.settimeout(2)
                            with peer.makefile("rb") as reader:
                                self.assertEqual(reader.read(4), b"ping")
                    finally:
                        client.close()

    def test_timed_out_and_refused_connections_are_closed(self):
        for error in (0, errno.ECONNREFUSED):
            with patch.object(socket, "socket") as create, patch("select.select") as wait:
                sock = create.return_value
                sock.connect_ex.return_value = errno.EWOULDBLOCK
                wait.return_value = ([], [], [sock] if error else [])
                sock.getsockopt.return_value = error
                with self.assertRaises(OSError if error else TimeoutError) as raised:
                    server_benchmark.connect_loopback(("127.0.0.1", 1234), 2, None)
                wait.assert_called_once_with([], [sock], [sock], 2)
                sock.close.assert_called_once_with()
                if error:
                    self.assertEqual(raised.exception.errno, error)
