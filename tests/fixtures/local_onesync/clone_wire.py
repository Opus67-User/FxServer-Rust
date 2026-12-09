import struct
import time


COMMAND_BYTES = (0, 8, 48, 44, 8, 4, 6, 8, 24, 8, 8, 12, 24)
DATA_LENGTH_OFFSET = {6: 4, 7: 6, 8: 6, 9: 6, 12: 6}


def message_id(name):
    value = 0
    for byte in name:
        value = (value + byte) * 1025 & 0xFFFFFFFF
        value ^= value >> 6
    value = value * 9 & 0xFFFFFFFF
    value ^= value >> 11
    return struct.pack("<I", value * 32769 & 0xFFFFFFFF)


CLONES = message_id(b"msgPackedClones")
NAK = message_id(b"gameStateNAck")
WORLD_GRID = message_id(b"msgWorldGrid3")


def data_commands(datagram):
    if len(datagram) < 2:
        return []
    header = int.from_bytes(datagram[:2], "big")
    if header & 0x4000:
        return []
    offset = 4 if header & 0x8000 else 2
    result = []
    while offset + 4 <= len(datagram):
        command = datagram[offset] & 15
        if not 0 < command < len(COMMAND_BYTES):
            return []
        end = offset + COMMAND_BYTES[command]
        if end > len(datagram):
            return []
        if command in DATA_LENGTH_OFFSET:
            length = struct.unpack_from(">H", datagram, offset + DATA_LENGTH_OFFSET[command])[0]
            if end + length > len(datagram):
                return []
            if command in (6, 7, 9):
                result.append((offset, end + length, datagram[end:end + length]))
            end += length
        offset = end
    return result if offset == len(datagram) else []


class CloneWire:
    def __init__(self):
        self.armed = False
        self.dropped = None
        self.finished = False
        self.reported_loss = False

    def outgoing(self, datagram, client):
        discarded = None
        for start, end, message in data_commands(datagram):
            if message.startswith(WORLD_GRID) and len(message) >= 12:
                offset, size = struct.unpack_from("<II", message, 4)
                entries = message[12:]
                if size == len(entries) and size % 4 == 0:
                    self.record(client, "grid", offset, entries.hex())
            if not message.startswith(CLONES) or len(message) < 12:
                continue
            header = struct.unpack_from("<Q", message, 4)[0]
            frame, index, final = header >> 8, (header >> 1) & 127, bool(header & 1)
            if self.dropped and self.dropped[0] == client and self.dropped[1] == frame:
                self.record(client, "fragment", frame, index, int(final))
                self.finished |= final
            if (
                self.armed and self.dropped is None and index == 1
                and not final and datagram[start] & 15 in (7, 9)
            ):
                self.dropped = client, frame
                self.record(client, "drop", frame, index)
                discarded = start, end
        if discarded is None:
            return datagram
        start, end = discarded
        forwarded = datagram[:start] + datagram[end:]
        header_bytes = 4 if datagram[0] & 0x80 else 2
        return forwarded if len(forwarded) > header_bytes else None

    def incoming(self, datagram, client):
        if not self.finished or self.reported_loss or self.dropped[0] != client:
            return
        for _, _, message in data_commands(datagram):
            if message.startswith(NAK) and len(message) >= 29 and message[4] & 1:
                frame, first, last = struct.unpack_from("<QQQ", message, 5)
                if first <= self.dropped[1] <= last <= frame:
                    self.record(client, "nak", frame, first, last)
                    self.reported_loss = True
                    return

    @staticmethod
    def record(client, kind, *values):
        print("WIRE", time.monotonic_ns(), client[1], kind, *values, flush=True)
