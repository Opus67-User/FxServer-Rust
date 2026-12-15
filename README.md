![FxServer-Rust — a local FiveM server written in Rust](docs/images/header.png)

Run a **local FiveM Freeroam server** with OneSync, Mumble voice and Lua resources.
This experimental port targets GTA V Legacy build 3889. Public server listing and
full FXServer compatibility are still in development.

[Setup guide](docs/guide.md) · [MySQL](docs/local-mysql.md) · [Compatibility](docs/native-compatibility.md) · [Roadmap](TODO.md)

## Set up a local FiveM server on Windows

1. [Download FXServer.exe](https://github.com/Pandatean/FxServer-Rust/releases/download/v0.1.0-beta.3/FXServer.exe) ([Beta 3](https://github.com/Pandatean/FxServer-Rust/releases/tag/v0.1.0-beta.3)) into a new writable folder on Windows 10 or 11 x64.
2. Double-click it, enter `n` for Local and set up [txAdmin](docs/txadmin.md) at http://127.0.0.1:40120. First launch needs internet.
3. Start the server in txAdmin. In FiveM press **F8** and enter `connect 127.0.0.1:30120`.

The launcher downloads and unpacks the txAdmin runtime without external `curl.exe`, `tar.exe` or 7-Zip.

On first launch, choose [Local or Online](docs/txadmin.md#network-setup) in the console. Enter `y` for Online or `n` for Local. Use the txAdmin wizard to create or select your server data. Online binds the game to `0.0.0.0`. Remote dashboard access and port forwarding require separate choices.

For standalone play run `.\FXServer.exe +exec server.cfg`. For [Asset Escrow](docs/asset-escrow.md#portable-release), put `sv_licenseKey` in the active private CFG. txAdmin starts the Rust server with Escrow automatically. [Build from source](docs/guide.md)

## Active OneSync players

A Linux loopback test kept **1,000 simulated players** connected and moving for 60 seconds in groups of 16. The server acknowledged 1,200,000 movement updates and delivered all 120,000 Lua replies and 60,000 damage events. Script p95 was 11.9 ms. The server socket recorded zero drops in this run. Production capacity depends on scripts, player density and network conditions.

Run `FX_ONESYNC_DICTIONARY="$PWD/server-data/onesync-dictionary.bin" cargo test --release --locked --test server_administration active_onesync_load -- --ignored --nocapture` on Linux. [Workload and controls](docs/benchmarks.md#active-onesync-players)

[Mixed gameplay and download tests](docs/benchmarks.md#stream-downloads-during-gameplay) add authenticated clothing, vehicle and map downloads. With 1,000 simulated players and 32 download workers, movement ACKs rose from 93.36% to 99.68–100% on a shared host. File throughput fell by 5–9% in these runs. With [separate CPU budgets](docs/benchmarks.md#udp-isolation-during-download-bursts), both updated runs delivered all 600,000 movement ACKs, 60,000 Lua replies and 30,000 damage events with zero server socket drops. Each run verified 9,000 synthetic files.

To repeat the 30-second burst, use the command above with `active_onesync_streaming` as the filter and set `LOAD_BURST=1 LOAD_WORKERS=32 LOAD_SECONDS=30`. For [simulated player links](docs/benchmarks.md#simulated-network-conditions) with jitter, packet loss and download limits, add `LOAD_WAN=1` and use `LOAD_SECONDS=60`. The updated run with separate CPU budgets recorded 99.90% movement ACKs and zero server socket drops.

## Large streaming resources

The server now prepares [large packs](docs/guide.md#large-streaming-resources) with up to 16 workers. For a 26,296-file clothing pack, median startup fell from 5.85 to 4.22 s with a new cache and from 0.39 to 0.28 s with a reused cache. The control needed higher limits to load the pack. All 26,296 downloads matched their source files. One of three new-cache runs took 13.09 s.

On the same Windows machine, eight-worker HTTP keep-alive throughput was 18,069 → 18,120 requests/s (p95 0.771 → 0.793 ms). Fresh TCP fell from 5,946 to 4,164 requests/s in Python (p95 1.274 → 1.395 ms). The native driver timed out at full load and measured 35,499 → 36,099 requests/s at reduced load (p95 277 → 278 µs). Median Lua batches of 500 iterations took 0.602 → 0.556 ms for named calls and 0.689 → 0.665 ms for hashes. All 13 checksums matched.

Build both versions with `cargo build --release --locked --bin fxserver-rust`. Run `stream_pack_benchmark.py` with three trials and `rust_pair_benchmark.py` with the two release executables. [Controls, commands and measurement limits](docs/benchmarks.md#large-streaming-resources)

## Preview 15 vs FXServer 38781

Windows 11 x64 · i7-13700H · [Preview 15 release notes](https://github.com/Pandatean/FxServer-Rust/releases/tag/v0.1.0-preview.15)

| Local benchmark | Stock | Rust |
| --- | ---: | ---: |
| Startup with 128 Lua resources | 1.150 s | 0.518 s |
| HTTP keep-alive, 8 workers | 8,784 req/s | 12,761 req/s |
| Fresh TCP, 8 native workers | 26,992 req/s | 40,421 req/s |

Stock authenticated its license during startup and closed some keep-alive connections. Rust ran without Escrow. Rust finished **17 of 18 Lua workloads** faster in both launch orders. All checksums matched.

![Lua batch times fell by 69.8% for KVP reads, 53.6% for GetConvarInt and 24.8% for the resource registry.](docs/images/benchmarks.svg)

[Results and reproduction steps](docs/benchmarks.md#fxserver-38781-vs-fxserver-rust) · [Raw measurements](docs/observations/2026-12-14/preview15.json)

## Earlier Rust builds compared

The [Windows packaging change](docs/benchmarks.md#windows-single-file-size) reduced the single EXE from **34.33 MB to 23.11 MB** (−32.7%) against `b5242120c`. Build both with `cargo xtask package` using the same bridge. Copy each package's `package/escrow-host.exe` to `before.exe` and `after.exe` respectively, then run `python -B tools/benchmarks/rust_pair_benchmark.py pair.json before.exe after.exe`.

In one launch order, eight-worker keep-alive throughput rose from 17,140 to 18,393 requests/s (p95 0.837 → 0.794 ms). Fresh TCP rose from 8,390 to 8,739 requests/s with worse p95 (1.235 → 1.300 ms). Named Lua batches took 0.569 → 0.558 ms and hashed batches 0.680 → 0.711 ms. All 13 checksums matched. These medians cover seven HTTP trials and nine Lua samples per workload. They exclude installation and do not establish a speedup.

In a synthetic 96-player test across eight routing buckets, OneSync frame time fell **67%** (1.014 → 0.333 ms). Both builds matched all 20 live State Bags checks with two FiveM clients. Warm startup with 512 manifests and 128 Lua VMs was nearly unchanged at 404 → 406 ms.

With eight native HTTP workers opening fresh TCP connections on Windows loopback, the server handled **36,736 → 39,635 requests/s (+7.9%)**. Response p95 fell from 280 to 259 µs. The original Python test measured 8,278 → 8,010 requests/s (−3.2%), with 36 wins per build. For 500 Lua iterations, named calls took 0.556 → 0.555 ms and hashed calls took 0.660 → 0.665 ms.

Build both revisions with `cargo build --release --locked --bin fxserver-rust`. Run `python -B tools/benchmarks/tcp_phases.py tcp.json before.exe after.exe` in both launch orders. [TCP measurements](docs/benchmarks.md#fresh-tcp-connections) · [P2 results](docs/benchmarks.md#network-and-game-ticks)

[Earlier HTTP and download trials](docs/http-stability.md) · [Pre-Preview 8 measurements](docs/http-before-preview8.md)
