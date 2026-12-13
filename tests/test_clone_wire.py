import contextlib
import io
from pathlib import Path
import struct
import sys
import unittest


sys.path.insert(0, str(Path(__file__).parent / "fixtures/local_onesync"))
from clone_wire import CLONES, NAK, WORLD_GRID, CloneWire, data_commands
from vehicle_probe import VehicleProbe, records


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


def vehicle_message(frame, kind, generation=999):
    fields = [(3, 5), (64, 120), (3, kind)]
    if kind == 3:
        fields.extend(((1, 0), (13, 64), (16, generation)))
    else:
        fields.extend(((13, 64), (16, 2)))
        if kind == 1:
            fields.extend(((4, 0), (32, 7)))
        fields.extend(((16, generation), (64, 0 if kind == 1 else 123), (32, 10), (12, 1), (8, 77)))
    bits = "".join(f"{value:0{width}b}" for width, value in fields) + "111"
    bits += "0" * (-len(bits) % 8)
    payload = int(bits, 2).to_bytes(len(bits) // 8, "big")
    return CLONES + struct.pack("<Q", frame << 8 | 3) + payload


class VehicleProbeTests(unittest.TestCase):
    def test_reads_fixed_slot_dependencies_and_rejects_truncation(self):
        self.assertEqual(list(records(vehicle_message(2, 1)[12:])), [("create", 64, 999, 2, 0, 0, 1)])
        self.assertEqual(list(records(vehicle_message(3, 2)[12:])), [("sync", 64, 999, 2, None, 123, 1)])
        self.assertEqual(list(records(vehicle_message(4, 3)[12:])), [("remove", 64, 999, 0, 0, 0, 0)])
        for end in range(12, len(vehicle_message(3, 2))):
            with self.assertRaises(ValueError):
                list(records(vehicle_message(3, 2)[12:end]))

    def test_drops_once_per_stage_for_the_same_generation_on_one_connection(self):
        class PlainBlocks:
            LZ4BlockError = ValueError

            @staticmethod
            def decompress(data, uncompressed_size):
                return data

        wire = VehicleProbe("drop", PlainBlocks)
        peer = ("127.0.0.1", 30400)
        other = ("127.0.0.1", 30401)
        kept = unreliable(b"other")
        with contextlib.redirect_stdout(io.StringIO()):
            for kind in (1, 2, 3):
                packet = datagram(kept, unreliable(vehicle_message(20 + kind, kind)))
                if kind != 1:
                    old = datagram(unreliable(vehicle_message(18, kind, 42)))
                    self.assertIs(wire.outgoing(old, peer), old)
                    self.assertIs(wire.outgoing(packet, other), packet)
                self.assertEqual(wire.outgoing(packet, peer), datagram(kept))
                self.assertIs(wire.outgoing(packet, peer), packet)
            report = NAK + struct.pack("<BQQQ", 9, 24, 21, 22)
            wire.incoming(datagram(unreliable(report)), peer)
        self.assertEqual(wire.drops, {"create": 21, "sync": 22, "remove": 23})
        self.assertEqual(wire.reported, {"create", "sync"})


if __name__ == "__main__":
    unittest.main()
