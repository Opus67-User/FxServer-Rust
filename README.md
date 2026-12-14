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

## Resource startup on main

With `exec @`, median startup time fell **38.8%** for 512 manifests (279 → 171 ms) and **19.2%** for 128 Lua VMs (439 → 355 ms). The six-resource Freeroam profile stayed near 46 ms. Stream caches use more disk.

For 500 Lua iterations, named calls took 0.558 → 0.598 ms and hashed calls took 0.709 → 0.676 ms. Eight keep-alive workers served 18,839 → 19,699 req/s (p95 0.74 → 0.72 ms). Fresh TCP throughput fell in the longer test.

Run [startup_scaling.py](tools/benchmarks/startup_scaling.py) with two release builds. [Workloads, commands and raw results](docs/benchmarks.md#startup-scaling)
