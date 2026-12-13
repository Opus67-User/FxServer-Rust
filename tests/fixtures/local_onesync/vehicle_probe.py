import struct

from clone_wire import CLONES, NAK, CloneWire, data_commands, message_id


ACK = message_id(b"gameStateAck")


def records(data):
    remaining = len(data) * 8
    block = int.from_bytes(data, "big")

    def read(width):
        nonlocal remaining
        remaining -= width
        if remaining < 0:
            raise ValueError("truncated clone record")
        return (block >> remaining) & ((1 << width) - 1)

    while True:
        kind = read(3)
        if kind == 7:
            return
        if kind == 5:
            read(64)
        elif kind == 3:
            alive = read(1)
            yield "remove", read(13), read(16), 0, alive, 0, 0
        elif kind in (1, 2):
            object_id = read(13)
            owner = read(16)
            entity_type = read(4) if kind == 1 else None
            if kind == 1:
                read(32)
            generation = read(16)
            dependency = read(64)
            read(32)
            size = read(12)
            remaining -= 8 * size
            if remaining < 0:
                raise ValueError("truncated clone payload")
            yield ("create" if kind == 1 else "sync"), object_id, generation, owner, entity_type, dependency, size
        else:
            raise ValueError(f"unknown clone record {kind}")


class VehicleProbe:
    def __init__(self, mode, blocks=None):
        if blocks is None:
            try:
                import lz4.block as blocks
            except ImportError as error:
                raise SystemExit("--vehicle-probe requires the optional Python lz4 package") from error
        self.lz4 = blocks
        self.drop = mode == "drop"
        self.tracked = None
        self.drops = {}
        self.reported = set()
        self.created = False
        self.mode = None
        self.invalid = False

    def outgoing(self, datagram, client):
        discarded = None
        for start, end, message in data_commands(datagram):
            if not message.startswith(CLONES) or len(message) <= 12:
                continue
            frame = struct.unpack_from("<Q", message, 4)[0] >> 8
            try:
                payload = self.lz4.decompress(message[12:], uncompressed_size=16384)
                decoded = list(records(payload))
            except (ValueError, self.lz4.LZ4BlockError):
                if not self.invalid:
                    CloneWire.record(client, "invalid-clones", frame)
                    self.invalid = True
                continue
            for kind, object_id, generation, owner, detail, dependency, size in decoded:
                if self.tracked is None and kind == "create" and detail == 0:
                    self.tracked = client, object_id, generation
                if self.tracked != (client, object_id, generation):
                    continue
                eligible = kind == "create" or self.created and (kind == "remove" or size > 0)
                action = "sent"
                if (self.drop and eligible and kind not in self.drops
                        and discarded is None and datagram[start] & 15 in (7, 9)):
                    self.drops[kind] = frame
                    discarded = start, end
                    action = "drop"
                elif kind == "create":
                    self.created = True
                CloneWire.record(client, action, kind, object_id, frame, owner, dependency, size)
        if discarded is None:
            return datagram
        start, end = discarded
        forwarded = datagram[:start] + datagram[end:]
        return forwarded if len(forwarded) > (4 if datagram[0] & 0x80 else 2) else None

    def incoming(self, datagram, client):
        if self.tracked is None or self.tracked[0] != client:
            return
        for _, _, message in data_commands(datagram):
            if message[:4] not in (NAK, ACK):
                continue
            mode = "nak" if message[:4] == NAK else "arq"
            if mode != self.mode:
                CloneWire.record(client, "mode", mode)
                self.mode = mode
            if mode == "nak" and len(message) >= 29 and message[4] & 1:
                frame, first, last = struct.unpack_from("<QQQ", message, 5)
                for kind, dropped in self.drops.items():
                    if kind not in self.reported and first <= dropped <= last <= frame:
                        CloneWire.record(client, "missing", kind, frame, first, last)
                        self.reported.add(kind)
