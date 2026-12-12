![FxServer-Rust — a local FiveM server written in Rust](docs/images/skyline.png)

Run a **local FiveM Freeroam server** with OneSync, Mumble voice and Lua resources.
This experimental port targets GTA V Legacy build 3889. Public server listing and
full FXServer compatibility are still in development.

[Setup guide](docs/guide.md) · [Node.js](docs/node-runtime.md) · [MySQL](docs/local-mysql.md) · [Compatibility](docs/native-compatibility.md) · [Roadmap](TODO.md)

## Set up a local FiveM server on Windows

Install stable Rust, Visual Studio C++ Build Tools and the Windows SDK.

1. Double-click [`setup.cmd`](setup.cmd) to build the server, download the base resources and start Freeroam.
2. Open FiveM, press **F8** and enter `connect 127.0.0.1:30120`.

Edit `server-data\server.cfg` to change settings. Start the server again with `server-data\run.cmd`.

## Performance benchmark

Windows · FXServer 38781 vs Rust · Intel Core i7-13700H

Rust finished **16 of 18 Lua workloads faster in both launch orders**. All checksums matched. The resource registry took 24.5% longer.

![Selected Lua results. Rust cut KVP read time by 68.4%, integer setting reads by 52.2% and resource file reads by 33.8%.](docs/images/benchmarks.png)

At eight HTTP workers with keep-alive, Rust served **11,963 vs 6,483 requests/s** with **1.37 vs 2.02 ms p95**. Stock closed some connections. With 32 workers and fresh TCP, stock led.

[All results and reproduction steps](docs/stock-vs-rust.md) · [Raw data](docs/observations/2026-12-12/stock-vs-rust.json) · [Earlier benchmarks](docs/guide.md#performance-benchmark)
