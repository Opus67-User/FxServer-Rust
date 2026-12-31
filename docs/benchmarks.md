# Benchmarks

Beta 42 against the original Windows FXServer 38790, measured on December 30, 2026 on one PC: Windows 11, i7-13700H, 32 GB. Both servers got the same resources and ran on localhost. The numbers do not predict gameplay latency or how many players fit on a server.

## Startup and memory

Time until all resources run and the server answers. Median of 5 starts for FXServer and 3 for Rust, for stream files 2 and 3.

| Workload | FXServer | Rust |
| --- | ---: | ---: |
| 128 Lua resources | 1,246 ms | **487 ms** |
| 8 JavaScript resources | 744 ms | **391 ms** |
| 4 resources with 2,000 stream files and 1 GB, first start | 22.3 s | **3.4 s** |
| The same, second start | 1,104 ms | **120 ms** |
| Memory with 128 Lua resources | 134 MB | **80 MB** |
| Memory with 8 JavaScript resources | **106 MB** | 134 MB |

Every JavaScript resource gets its own Node.js process here, so that resources cannot read each other's memory. That costs memory.

FXServer also checks its license online during the start. Rust ran in Local mode without that check.

## HTTP

Requests for `/dynamic.json`, median of 14 rounds in both launch orders.

| Connections | FXServer | Rust | FXServer p95 | Rust p95 |
| --- | ---: | ---: | ---: | ---: |
| 1 open connection | 897/s | **7,371/s** | 13.0 ms | **0.1 ms** |
| 8 open connections | 8,004/s | **16,624/s** | 1.5 ms | **0.9 ms** |
| 32 open connections | 10,139/s | **15,377/s** | 12.5 ms | **4.1 ms** |
| 8 workers, a new connection for each request | 22,150/s | **32,496/s** | 0.43 ms | **0.31 ms** |

## Lua

Median of 18 batches in both launch orders, in ms. Lower is better. The table in the last seven rows is a player with a `vector3` and 20 items.

| Workload | FXServer | Rust | |
| --- | ---: | ---: | --- |
| 15,000 KVP reads | 10.12 | **3.98** | 2.5 times as fast |
| 25,000 `GetConvarInt` | 10.55 | **5.74** | 1.8 times |
| 2,000 KVP changes without saving | 16.87 | **10.07** | 1.7 times |
| 4,000 natives by hash | 0.80 | **0.51** | 1.6 times |
| 4,000 natives by name | 1.14 | **0.83** | 1.4 times |
| 5,000 rounds of resource information | 35.01 | **25.57** | 1.4 times |
| 2,000 `LoadResourceFile` | 173.8 | **130.7** | 1.3 times |
| Math in a loop | 1.31 | **0.98** | 1.3 times |
| 25,000 `GetResourceState` | 3.93 | **3.27** | 1.2 times |
| 300 KVP searches | 3.17 | **2.95** | 1.1 times |
| 3 `VerifyPasswordHash` | **256.5** | 266.3 | 4% slower |
| 25,000 `GetHashKey` | **2.94** | 3.65 | 24% slower |
| 1,000 `TriggerClientEvent` | 6.65 | **6.04** | 1.1 times |
| 1,000 `msgpack.pack` | 5.68 | **5.10** | 1.1 times |
| 1,000 `msgpack.unpack` | 6.52 | **6.21** | about the same |
| 1,000 `json.decode` | 7.79 | 7.56 | about the same |
| 1,000 `GlobalState` reads | 7.34 | 7.20 | about the same |
| 1,000 `TriggerEvent` | 16.99 | 16.79 | about the same |
| 1,000 `json.encode` | **3.86** | 6.15 | 59% slower |

Other programs were open during the runs, and single runs differed by up to 50%. Differences below about 10% mean nothing.

## How to repeat

You need Python with `psutil`, the original server in a folder of its own, and a license key in `CFX_BENCH_LICENSE_KEY`. Cfx refuses license checks after many starts in a short time (HTTP 429), so leave about a minute between the commands.

```powershell
python -B tools/benchmarks/stock_startup.py --stock $stock --rust $rust --output startup.json
python -B tools/benchmarks/server_benchmark.py --stock $stock --rust $rust --output first.json
python -B tools/benchmarks/server_benchmark.py --stock $stock --rust $rust --output second.json --reverse-order
python -B tools/benchmarks/tcp_phases.py connections.json $rust --stock $stock
```

Two builds of this server are compared with `python -B tools/benchmarks/rust_pair_benchmark.py result.json before.exe after.exe`. Report the losses with the wins.

Older results, also for player load and databases, are in the [Beta 42 version](https://github.com/Opus67-User/FxServer-Rust/blob/v0.1.0-beta.42/docs/benchmarks.md) of this page.
