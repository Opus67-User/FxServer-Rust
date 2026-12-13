import argparse
import asyncio
import random
import sys

from clone_wire import CloneWire
from vehicle_probe import VehicleProbe


HOST = "127.0.0.1"
MAX_PENDING = 4096
MAX_LINKS = 16


class Link(asyncio.DatagramProtocol):
    def __init__(self, proxy, client):
        self.proxy = proxy
        self.client = client

    def datagram_received(self, data, _):
        if self.proxy.clone_wire is not None:
            forwarded = self.proxy.clone_wire.outgoing(data, self.client)
            self.proxy.clone_fragments_dropped += int(forwarded is not data)
            if forwarded is None:
                self.proxy.dropped += 1
                return
            data = forwarded
        self.proxy.schedule(self.proxy.front.sendto, data, self.client)


class Proxy(asyncio.DatagramProtocol):
    def __init__(self, settings):
        self.settings = settings
        self.backend = (HOST, settings.backend_port)
        self.random = random.Random(settings.seed)
        self.loop = asyncio.get_running_loop()
        self.started = self.loop.time()
        self.links = {}
        self.pending = 0
        self.forwarded = 0
        self.dropped = 0
        self.burst_dropped = 0
        self.burst_ends = 0
        self.clone_wire = CloneWire() if settings.clone_wire else None
        if settings.vehicle_probe:
            self.clone_wire = VehicleProbe(settings.vehicle_probe)
        self.clone_fragments_dropped = 0

    def connection_made(self, transport):
        self.front = transport

    def datagram_received(self, data, client):
        if self.clone_wire is not None:
            self.clone_wire.incoming(data, client)
        if client not in self.links:
            if len(self.links) >= MAX_LINKS:
                return
            self.links[client] = self.loop.create_task(
                self.loop.create_datagram_endpoint(
                    lambda: Link(self, client), remote_addr=self.backend
                )
            )
        self.schedule(self.to_backend, data, client)

    def to_backend(self, data, client):
        link = self.links[client]
        if link.done():
            transport, _ = link.result()
            transport.sendto(data)
        else:
            link.add_done_callback(lambda task: task.result()[0].sendto(data))

    def schedule(self, send, data, address):
        bursting = self.loop.time() < self.burst_ends
        if self.settings.burst_every_ms:
            elapsed_ms = (self.loop.time() - self.started) * 1000
            bursting = bursting or (
                elapsed_ms >= self.settings.burst_every_ms
                and elapsed_ms % self.settings.burst_every_ms < self.settings.burst_duration_ms
            )
        if bursting:
            self.dropped += 1
            self.burst_dropped += 1
            return
        if self.pending >= MAX_PENDING or self.random.random() * 100 < self.settings.loss:
            self.dropped += 1
            return
        delay = self.settings.delay + self.random.uniform(
            -self.settings.jitter, self.settings.jitter
        )
        self.pending += 1

        def deliver():
            self.pending -= 1
            self.forwarded += 1
            send(data, address)

        self.loop.call_later(delay / 1000, deliver)

    async def http(self, client_reader, client_writer):
        async def copy(reader, writer):
            while data := await reader.read(65536):
                writer.write(data)
                await writer.drain()
            if writer.can_write_eof():
                writer.write_eof()

        try:
            server_reader, server_writer = await asyncio.open_connection(*self.backend)
            try:
                await asyncio.gather(
                    copy(client_reader, server_writer), copy(server_reader, client_writer)
                )
            except ConnectionError:
                pass
            finally:
                server_writer.close()
        finally:
            client_writer.close()

    async def commands(self):
        while line := await asyncio.to_thread(sys.stdin.readline):
            command = line.strip()
            if command == "drop-clone" and self.clone_wire is not None:
                self.clone_wire.armed = True
                print("clone drop armed", flush=True)
            if command != "burst" or not self.settings.burst_on_stdin:
                continue
            duration = self.settings.burst_duration_ms / 1000
            dropped_before = self.burst_dropped
            self.burst_ends = self.loop.time() + duration
            print("burst started", flush=True)
            await asyncio.sleep(duration)
            print(f"burst ended dropped={self.burst_dropped - dropped_before}", flush=True)


async def run(settings):
    proxy = Proxy(settings)
    await proxy.loop.create_datagram_endpoint(
        lambda: proxy, local_addr=(HOST, settings.port)
    )
    server = await asyncio.start_server(proxy.http, HOST, settings.port)
    async with server:
        if settings.burst_on_stdin or settings.clone_wire:
            asyncio.create_task(proxy.commands())
        print(
            f"Ready on {HOST}:{settings.port}; per datagram "
            f"{settings.delay} ms +/- {settings.jitter} ms, loss {settings.loss}%",
            flush=True,
        )
        while True:
            await asyncio.sleep(10)
            print(
                f"forwarded={proxy.forwarded} dropped={proxy.dropped} "
                f"burst_dropped={proxy.burst_dropped} "
                f"clone_fragments_dropped={proxy.clone_fragments_dropped} pending={proxy.pending}",
                flush=True,
            )


parser = argparse.ArgumentParser()
parser.add_argument("--port", type=int, required=True)
parser.add_argument("--backend-port", type=int, required=True)
parser.add_argument("--delay", type=float, default=80)
parser.add_argument("--jitter", type=float, default=15)
parser.add_argument("--loss", type=float, default=1)
parser.add_argument("--burst-every-ms", type=int, default=0)
parser.add_argument("--burst-duration-ms", type=int, default=0)
parser.add_argument("--burst-on-stdin", action="store_true")
probes = parser.add_mutually_exclusive_group()
probes.add_argument("--clone-wire", action="store_true")
probes.add_argument("--vehicle-probe", choices=("observe", "drop"))
parser.add_argument("--seed", type=int, default=3889)
args = parser.parse_args()
if not 0 <= args.jitter <= args.delay or not 0 <= args.loss <= 100:
    parser.error("delay, jitter, and loss are out of range")
if args.burst_on_stdin and (args.burst_every_ms or args.burst_duration_ms <= 0):
    parser.error("stdin bursts require a positive duration and no periodic interval")
if not args.burst_on_stdin and (args.burst_every_ms or args.burst_duration_ms) and not (
    0 < args.burst_duration_ms < args.burst_every_ms
):
    parser.error("burst duration must be positive and shorter than the interval")
with asyncio.Runner(loop_factory=asyncio.SelectorEventLoop) as runner:
    runner.run(run(args))
