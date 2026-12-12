![FxServer-Rust — a local FiveM server written in Rust](docs/images/skyline.svg)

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

Windows release builds on a Ryzen 5 5500. Both Rust revisions produced matching checksums across 13 Lua workloads.

![Median Lua batch times, before and after. GetConvarInt 11.436 to 6.514 ms, named calls 1.245 to 1.037 ms, hash calls 0.937 to 0.983 ms.](docs/images/lua.svg)

With eight HTTP workers and keep-alive, throughput fell from **7,095 to 7,030 requests/s** and p95 latency rose from **2.105 to 2.169 ms**.

[Reproduce the measurements](docs/runtime-performance.md) · [Stock FXServer comparison](docs/readme-benchmark-audit.md) · [Benchmark commands](docs/guide.md#performance-benchmark)
