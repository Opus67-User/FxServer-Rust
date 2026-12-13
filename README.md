![FxServer-Rust — a local FiveM server written in Rust](docs/images/header.png)

Run a **local FiveM Freeroam server** with OneSync, Mumble voice and Lua resources.
This experimental port targets GTA V Legacy build 3889. Public server listing and
full FXServer compatibility are still in development.

[Setup guide](docs/guide.md) · [Node.js](docs/node-runtime.md) · [MySQL](docs/local-mysql.md) · [Ox Core](docs/ox-core.md) · [Compatibility](docs/native-compatibility.md) · [Roadmap](TODO.md)

## Set up a local FiveM server on Windows

1. [Download release.zip](https://github.com/Pandatean/FxServer-Rust/releases/download/v0.1.0-preview.6/release.zip) and extract it to a new writable folder on Windows 11 x64.
2. Start `run.cmd` for Freeroam or double-click [`FXServer.exe`](docs/txadmin.md#portable-windows-preview) for txAdmin. First launch needs internet.
3. Open FiveM, press **F8** and enter `connect 127.0.0.1:30120`.

Edit `server.cfg` in the extracted folder. For existing server data, run `C:\path\to\FXServer.exe +exec server.cfg` from its folder. [Build from source](docs/guide.md#quick-start)

For source builds, see [Windows FxDK resource control](docs/fxdk.md),
[trusted yarn and webpack builds](docs/resource-host-comparison.md#builders-and-chat),
[loopback RCON](docs/native-compatibility.md#loopback-udp-status) and
[local HTTPS and HTTP/2](docs/native-compatibility.md#per-address-tcp-connection-limit).

## Performance benchmark

Windows · FXServer 38781 vs Rust · Intel Core i7-13700H

Rust finished **16 of 18 Lua workloads faster in both launch orders**. All checksums matched. The resource registry took 24.5% longer.

![Selected Lua results. Rust cut KVP read time by 68.4%, integer setting reads by 52.2% and resource file reads by 33.8%.](docs/images/benchmarks.svg)

At eight HTTP workers with keep-alive, Rust served **11,963 vs 6,483 requests/s** with **1.37 vs 2.02 ms p95**. Stock closed some connections. With 32 workers and fresh TCP, stock led.

[All results and reproduction steps](docs/stock-vs-rust.md) · [Raw data](docs/observations/2026-12-12/stock-vs-rust.json) · [Earlier benchmarks](docs/guide.md#performance-benchmark)
