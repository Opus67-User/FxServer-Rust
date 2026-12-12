from array import array
from contextlib import contextmanager
import math
from pathlib import Path
import socket
import ssl
import struct
import sys

import av


RATE = 48000
SAMPLES = RATE // 50
FRAMES = 25
VERSION, AUDIO, AUTHENTICATE, PING, REJECT, SERVER_SYNC = range(6)
USER_STATE = 9


def send(stream, kind, body):
    stream.write(struct.pack(">HI", kind, len(body)) + body)
    stream.flush()


def receive(stream, expected):
    while True:
        kind, length = struct.unpack(">HI", stream.read(6))
        if length > 8192:
            raise ValueError(f"Oversized Mumble frame of {length} bytes")
        body = stream.read(length)
        if len(body) != length or kind == REJECT:
            raise ValueError(f"Incomplete frame or rejected login, type {kind}")
        if kind == expected:
            return body


def text_field(number, value):
    if len(value) >= 128:
        raise ValueError("Expected a short protobuf field")
    return bytes([number << 3 | 2, len(value)]) + value


@contextmanager
def client(context, port, name, udp):
    with socket.create_connection(("127.0.0.1", port), timeout=5) as sock:
        with context.wrap_socket(sock, server_hostname="localhost") as tls, tls.makefile("rwb") as stream:
            receive(stream, VERSION)
            version = b"\x08\x84\x84\x04" + text_field(2, b"CitizenFX Client")
            send(stream, VERSION, version + text_field(4, b"Cfx/Embedded"))
            send(stream, AUTHENTICATE, text_field(1, name) + b"\x28\x01")
            setup = receive(stream, 15)
            sync = receive(stream, SERVER_SYNC)
            if len(sync) < 2 or sync[0] != 8 or not 0 < sync[1] < 128:
                raise ValueError("Expected a one-byte session ID from the fresh listener")
            session = sync[1]
            send(stream, USER_STATE, bytes([8, session]) + text_field(12, b"Manual placement\0"))
            send(stream, PING, b"\x08\x01")
            receive(stream, PING)
            if not udp:
                yield stream, session, None
                return
            from pymumble_py3.crypto import CryptStateOCB2

            if len(setup) != 54 or setup[::18] != b"\x0a\x12\x1a" or setup[1::18] != b"\x10" * 3:
                raise ValueError("Unexpected Mumble crypt setup")
            cipher = CryptStateOCB2()
            cipher.set_key(setup[2:18], setup[20:36], setup[38:])
            with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as media:
                media.settimeout(4)
                media.connect(("127.0.0.1", port))
                for i in range(4):
                    ping = bytes([0x20, i])
                    send_udp(media, cipher, ping)
                    if read_udp(media, cipher) != ping:
                        raise ValueError("Incorrect Mumble UDP ping reply")
                yield media, session, cipher


def send_udp(media, cipher, packet):
    media.send(cipher.encrypt(packet)[:len(packet) + 4])


def read_udp(media, cipher):
    datagram = media.recv(1024)
    return cipher.decrypt(datagram, len(datagram) - 4)


def measure(samples, frequency):
    angle = math.tau * frequency / RATE
    power = sum(value * value for value in samples) / len(samples)
    rms = math.sqrt(power)
    sine = sum(x * math.sin(i * angle) for i, x in enumerate(samples))
    cosine = sum(x * math.cos(i * angle) for i, x in enumerate(samples))
    tone_power = 2 * (sine * sine + cosine * cosine) / len(samples) ** 2
    fraction = tone_power / power if power else 0
    if not 4000 <= rms <= 12000 or fraction < 0.90:
        raise ValueError(f"Expected {frequency} Hz, got RMS {rms:.1f}, tone power {fraction:.1%}")
    return rms, fraction


def transfer(sender, receiver, frequency):
    source, session, outgoing = sender
    destination, peer, incoming = receiver
    encoder = av.CodecContext.create("libopus", "w")
    decoder = av.CodecContext.create("libopus", "r")
    encoder.bit_rate = 32000
    for codec in encoder, decoder:
        codec.sample_rate = RATE
        codec.layout = "mono"
        codec.format = "s16"
        codec.open()
    position = struct.pack("<4f", 1.5, 2.5, 3.5, 15.0)
    samples = array("h")
    for sequence in range(FRAMES):
        frame = av.AudioFrame(format="s16", layout="mono", samples=SAMPLES)
        frame.sample_rate = RATE
        start = sequence * SAMPLES
        phase = math.tau * frequency / RATE
        pcm = array("h", (round(12000 * math.sin(phase * i)) for i in range(start, start + SAMPLES)))
        frame.planes[0].update(pcm)
        packet, = encoder.encode(frame)
        size = packet.size | (0x2000 if sequence == FRAMES - 1 else 0)
        length = bytes([size]) if size < 128 else struct.pack(">H", size | 0x8000)
        prefix = bytes([sequence]) + length
        body = prefix + bytes(packet) + position
        audio = b"\x80" + body
        if outgoing is None:
            send(source, AUDIO, audio)
            received = receive(destination, AUDIO)
        else:
            send_udp(source, outgoing, audio)
            received = read_udp(destination, incoming)
        if received[0] != 0x83 or received[1] != session or received[2:] != body:
            raise ValueError(f"Unexpected relay from session {session} at frame {sequence}")
        payload = received[2 + len(prefix):-len(position)]
        decoded, = decoder.decode(av.Packet(payload))
        if decoded.samples != SAMPLES or decoded.sample_rate != RATE:
            raise ValueError(f"Unexpected Opus output at frame {sequence}")
        samples.extend(memoryview(decoded.planes[0]).cast("h")[:SAMPLES])
    rms, fraction = measure(samples[SAMPLES:], frequency)
    mode = "TLS" if outgoing is None else "UDP"
    print(f"{mode} {session} -> {peer}, {FRAMES} Opus packets, {len(samples)} samples, "
          f"RMS {rms:.1f}, {fraction:.1%} power at {frequency} Hz")


def main():
    port = int(sys.argv[1])
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
    context.load_verify_locations(cadata=Path(sys.argv[2]).read_bytes())
    udp = sys.argv[3] == "udp"
    with client(context, port, b"[1] First", udp) as first, client(context, port, b"[2] Second", udp) as second:
        if first[1] == second[1]:
            raise ValueError("Duplicate voice session")
        transfer(first, second, 500)
        transfer(second, first, 1000)


if __name__ == "__main__":
    main()
