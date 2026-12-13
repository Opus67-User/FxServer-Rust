![FxServer-Rust — a local FiveM server written in Rust](docs/images/header.png)

Run a **local FiveM Freeroam server** with OneSync, Mumble voice and Lua resources.
This experimental port targets GTA V Legacy build 3889. Public server listing and
full FXServer compatibility are still in development.

[Setup guide](docs/guide.md) · [Node.js](docs/node-runtime.md) · [MySQL](docs/local-mysql.md) · [Ox Core](docs/ox-core.md) · [Compatibility](docs/native-compatibility.md) · [Roadmap](TODO.md)

## Set up a local FiveM server on Windows

1. [Download release.zip](https://github.com/Pandatean/FxServer-Rust/releases/download/v0.1.0-preview.8/release.zip) and extract it to a new writable folder on Windows 11 x64.
2. Start `run.cmd` for Freeroam or double-click [`FXServer.exe`](docs/txadmin.md#portable-windows-preview) for txAdmin. First launch needs internet.
3. Open FiveM, press **F8** and enter `connect 127.0.0.1:30120`.

For [licensed client assets](docs/asset-escrow.md#portable-release), configure your private key in `server.cfg` and start `escrow.cmd`.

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

## Resource startup and runtime on dev

Windows · AMD Ryzen 5 5500 · Rust baseline `cc8a427` and optimized build `dcbf5b6` · December 13, 2026

Starting **128 resources without scripts took 245 ms, down from 821 ms**. Peak working set at readiness fell from 84.1 to 11.9 MiB. With 128 idle scripted resources, the server used 29.7 versus 32.4 million CPU cycles per second. Serving a configuration with 1,024 stream files took 0.325 versus 4.061 ms.

The mixed Lua registry probe fell from 42.68 to 23.18 ms. All 13 Lua checksums matched. With eight keep-alive workers, throughput rose from 6,432 to 6,454 requests/s and p95 fell from 2.355 to 2.317 ms. **Some controls were slower.** Eight workers opening fresh TCP connections lost 8.3% throughput in the standard suite. Follow-ups ranged from +4.1% to −1.5%. Single-file download time varied from −13.2% on shared packs to +12.9% on repeated live requests. These measurements do not establish that every workload is regression-free.

To reproduce, build both revisions on the same host with `cargo build --release --locked`. Save each `target/release/fxserver-rust.exe` under the corresponding name below. Run the scripts from the optimized checkout, with other load kept as stable as possible.

```powershell
python -B tools/resource_performance.py paired.json baseline.exe candidate.exe --rounds 7
python -B tools/startup_stream_benchmark.py baseline.exe base-startup.json
python -B tools/startup_stream_benchmark.py candidate.exe after-startup.json
python -B tools/timer_benchmark.py baseline.exe candidate.exe timer.json
python -B tools/resource_performance.py controls baseline.exe candidate.exe --controls
python -B tools/resource_performance.py warm-downloads.json baseline.exe candidate.exe --downloads
python -B tools/resource_performance.py sustained.json baseline.exe candidate.exe --sustained
python -B tools/rust_pair_benchmark.py tcp-forward.json baseline.exe candidate.exe --tcp-control
python -B tools/rust_pair_benchmark.py tcp-reverse.json candidate.exe baseline.exe --tcp-control
1..3 | ForEach-Object {
    python -B tools/rust_pair_benchmark.py "forward-$_.json" baseline.exe candidate.exe
    python -B tools/rust_pair_benchmark.py "reverse-$_.json" candidate.exe baseline.exe
}
```

[All ten workloads, controls and limitations](docs/resource-performance.md) · [Raw samples](docs/observations/2026-12-13/resources/)
