![FxServer-Rust — a local FiveM server written in Rust](docs/images/header.png)

Run a **local FiveM Freeroam server** with OneSync, Mumble voice and Lua resources.
This experimental port targets GTA V Legacy build 3889. Public server listing and
full FXServer compatibility are still in development.

[Setup guide](docs/guide.md) · [MySQL](docs/local-mysql.md) · [Compatibility](docs/native-compatibility.md) · [Roadmap](TODO.md)

## Set up a local FiveM server on Windows

1. [Download FXServer.exe](https://github.com/Pandatean/FxServer-Rust/releases/download/v0.1.0-preview.14/FXServer.exe) into a new writable folder on Windows 11 x64.
2. Double-click it and set up [txAdmin](docs/txadmin.md) at http://127.0.0.1:40120. First launch needs internet.
3. Start the server in txAdmin. In FiveM press **F8** and enter `connect 127.0.0.1:30120`.

For standalone play run `.\FXServer.exe +exec server.cfg`. For [Asset Escrow](docs/asset-escrow.md#portable-release), put `sv_licenseKey` in the active private CFG. txAdmin starts the Rust server with Escrow automatically. [Build from source](docs/guide.md)

## Performance benchmark

**txAdmin in Preview 14** · Five warm launches with the same profile gave a median **0.76 s** to the first dashboard response and **0.93 s** to the Rust server. To compare, alternate normal launches with `FXServer.exe --txadmin-cfx`. [Setup and controls](docs/benchmarks.md#txadmin-startup)

Windows · FXServer 38781 vs Rust · Intel Core i7-13700H

Rust finished **16 of 18 Lua workloads faster in both launch orders**. All checksums matched. The resource registry took 24.5% longer.

![Selected Lua results. Rust cut KVP read time by 68.4%, integer setting reads by 52.2% and resource file reads by 33.8%.](docs/images/benchmarks.svg)

At eight HTTP workers with keep-alive, Rust served **11,963 vs 6,483 requests/s** with **1.37 vs 2.02 ms p95**. Stock closed some connections. With 32 workers and fresh TCP, stock led.

[All results and reproduction steps](docs/benchmarks.md#fxserver-38781-vs-fxserver-rust) · [Raw data](docs/observations/2026-12-12/stock-vs-rust.json)

## Performance on main

In a synthetic 96-player test across eight routing buckets, OneSync frame time fell **67%** (1.014 → 0.333 ms). Both builds matched all 20 live State Bags checks with two FiveM clients. Warm startup with 512 manifests and 128 Lua VMs was nearly unchanged at 404 → 406 ms.

With eight native HTTP workers opening fresh TCP connections on Windows loopback, the server handled **36,736 → 39,635 requests/s (+7.9%)**. Response p95 fell from 280 to 259 µs. The original Python test measured 8,278 → 8,010 requests/s (−3.2%), with 36 wins per build. For 500 Lua iterations, named calls took 0.556 → 0.555 ms and hashed calls took 0.660 → 0.665 ms.

Build both revisions with `cargo build --release --locked --bin fxserver-rust`. Run `python -B tools/benchmarks/tcp_phases.py tcp.json before.exe after.exe` in both launch orders. [TCP measurements](docs/benchmarks.md#fresh-tcp-connections) · [P2 results](docs/benchmarks.md#network-and-game-ticks)
