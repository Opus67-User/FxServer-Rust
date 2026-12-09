import contextlib
import io
from pathlib import Path
import struct
import sys
import unittest


sys.path.insert(0, str(Path(__file__).parent / "fixtures/local_onesync"))
from clone_wire import CLONES, NAK, WORLD_GRID, CloneWire, data_commands


def unreliable(message):
    return struct.pack(">BBHHH", 7, 1, 0, 0, len(message)) + message


def datagram(*commands):
    return b"\x80\x01\x12\x34" + b"".join(commands)


class CloneWireTests(unittest.TestCase):
    def test_preserves_other_commands_and_matches_the_clients_nak(self):
        wire = CloneWire()
        wire.armed = True
        client = ("127.0.0.1", 30111)
        opening = unreliable(CLONES + struct.pack("<Q", 0x1702))
        following = unreliable(CLONES + struct.pack("<Q", 0x1704))
        final = unreliable(CLONES + struct.pack("<Q", 0x1707))
        grid = unreliable(WORLD_GRID + struct.pack("<II", 40, 4) + b"\x20\x21\x01\x00")
        unrelated = unreliable(NAK + struct.pack("<BQQQ", 9, 24, 22, 22))
        matching = unreliable(NAK + struct.pack("<BQQQ", 9, 25, 23, 24))
        with contextlib.redirect_stdout(io.StringIO()) as output:
            self.assertEqual(
                wire.outgoing(datagram(grid, opening, following), client),
                datagram(grid, following),
            )
            wire.incoming(datagram(unrelated), client)
            wire.incoming(datagram(matching), ("127.0.0.1", 30112))
            self.assertFalse(wire.reported_loss)
            wire.incoming(datagram(matching), client)
            self.assertTrue(wire.reported_loss)
            self.assertEqual(wire.outgoing(datagram(final), client), datagram(final))
        self.assertEqual(
            [line.split()[3:] for line in output.getvalue().splitlines()],
            [
                ["grid", "40", "20210100"],
                ["drop", "23", "1"],
                ["fragment", "23", "2", "0"],
                ["nak", "25", "23", "24"],
                ["fragment", "23", "3", "1"],
            ],
        )

    def test_ignores_truncated_and_compressed_datagrams(self):
        valid = datagram(unreliable(CLONES + struct.pack("<Q", 0x1702)))
        self.assertEqual(len(data_commands(valid)), 1)
        self.assertEqual(data_commands(valid[:-1]), [])
        self.assertEqual(data_commands(b"\xc0" + valid[1:]), [])


if __name__ == "__main__":
    unittest.main()
