# Benchmarks

## txAdmin startup

Windows 11 x64, i7-13700H, [3194ccad1](https://github.com/Pandatean/FxServer-Rust/commit/3194ccad13689800646a0946c63430aed9c6a1c1). Medians from five warm launches per mode.

| Elapsed from launch | Cfx host | Rust with Node 22 |
| --- | ---: | ---: |
| First dashboard HTML | 8.48 s | 0.76 s |
| Rust game server ready | 16.78 s | 0.93 s |

Build the [single EXE](svadhesive.md) once. Use the same installed folder, local default resources and configured auto-start profile without a license key. Set `TXDEV_VERBOSE=true` for cache timings. Alternate `FXServer.exe` and `FXServer.exe --txadmin-cfx`, reversing order each round. Discard one warm-up per mode. Time the first complete HTTP 200 response for the dashboard's `/` and the game's `/dynamic.json`. Check the hostname, a gzipped static asset, loopback binding and unchanged profile. No browser rendering, Escrow or player joins were timed.

The original [monitor loop](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-monitor/src/MonitorInstance.cpp) ticks every 50 ms. txAdmin's static cache took 7,799 ms there and 183 ms in the Node 22 host. Public IP retries delayed auto-start on this network. The local host skips those startup probes. All 155 monitor files matched the original archive.

**Game-only controls.** Run [server_benchmark.py](../tools/benchmarks/server_benchmark.py) helpers with two Rust release builds (`48815c693`, `3194ccad1`), `launch(..., stock=False)` and both launch orders. All 13 Lua checksums matched over nine samples. In the baseline-first run, 500 named / hashed iterations took 0.58 / 0.71 ms before and 0.55 / 0.67 ms after. Registry time rose from 14.47 to 15.21 ms.

Eight keep-alive workers delivered 19,441 then 19,326 req/s at 0.75 then 0.77 ms p95. Fresh TCP throughput fell in both short runs (6,747 to 5,367 and 6,848 to 5,590 req/s). This did not repeat in 14 alternating rounds of 1,600 requests each (7,796 to 7,876 req/s, p95 1.37 to 1.35 ms).

## FXServer 38781 vs FxServer-Rust

On Windows with an i7-13700H, Rust `dad84fb3b` was faster on 16 of 18 Lua workloads in both launch orders. All checksums matched. Registry reads were slower and password timing varied by order.

| HTTP, 8 keep-alive workers | Rust | FXServer |
| --- | ---: | ---: |
| Requests per second | 11,963 | 6,483 |
| p95 latency | 1.37 ms | 2.02 ms |

Stock closed some connections and led with 32 fresh TCP workers. These local tests do not measure gameplay latency or player capacity.

[Raw data](observations/2026-12-12/stock-vs-rust.json) · [Reproduce](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/benchmarks.md#reproduce)

## Resource startup

On a Ryzen 5 5500, starting 128 resources without scripts took 245 ms on `dcbf5b6` and 821 ms on `cc8a427`. Peak working set fell from 84.1 to 11.9 MiB. Fresh TCP throughput fell 8.3% in one control.

[Raw data](observations/2026-12-13/resources/) · [Reproduce](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/benchmarks.md#reproduce-the-resource-tests) · [Earlier measurements](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/benchmarks.md#earlier-measurements)
