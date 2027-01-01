# Benchmarks

Beta 49 against the original Windows FXServer 38790, measured on December 31, 2026 on one PC: Windows 11, i7-13700H, 32 GB. Both servers got the same resources and ran on localhost. The numbers do not predict gameplay latency or how many players fit on a server.

Beta 51 was compared only with the build before it, see [below](#beta-51).

## Startup and memory

Time until all resources run and the server answers. Median of 5 starts. The two rows with stream files come from only one start of FXServer and two of Rust.

| Workload | FXServer | Rust |
| --- | ---: | ---: |
| 128 Lua resources | 1,311 ms | **468 ms** |
| 8 JavaScript resources | 717 ms | **313 ms** |
| 4 resources with 2,000 stream files and 1 GB, first start | 18.0 s | **3.4 s** |
| The same, second start | 814 ms | **136 ms** |
| Memory with 128 Lua resources | 133 MB | **81 MB** |
| Memory with 8 JavaScript resources | **104 MB** | 136 MB |

Every JavaScript resource gets its own Node.js process here, so that resources cannot read each other's memory. That costs memory.

FXServer also checks its license online during the start. Rust ran in Local mode without that check.

## HTTP

Requests for `/dynamic.json`, median of 14 rounds in both launch orders.

| Connections | FXServer | Rust | FXServer p95 | Rust p95 |
| --- | ---: | ---: | ---: | ---: |
| 1 open connection | 967/s | **9,977/s** | 13.3 ms | **0.1 ms** |
| 8 open connections | 12,141/s | **15,780/s** | 1.3 ms | **1.0 ms** |
| 32 open connections | 11,903/s | **14,461/s** | 5.5 ms | **4.5 ms** |
| 1 worker, a new connection for each request | **195/s** | 131/s | 15.7 ms | 15.9 ms |
| 8 workers, a new connection for each request | 5,042/s | **6,323/s** | 1.6 ms | **1.3 ms** |
| 32 workers, a new connection for each request | 7,027/s | **8,120/s** | 14.4 ms | **5.9 ms** |

The rows with new connections were measured with a client written in Python. The Beta 42 version of this page used a faster client, so compare them only within this table.

## Lua

Median of 18 batches in both launch orders, in ms. Lower is better. The table in the last seven rows is a player with a `vector3` and 20 items.

| Workload | FXServer | Rust | |
| --- | ---: | ---: | --- |
| 15,000 KVP reads | 10.63 | **4.50** | 2.4 times as fast |
| 25,000 `GetConvarInt` | 12.84 | **6.76** | 1.9 times |
| 2,000 KVP changes without saving | 18.48 | **9.84** | 1.9 times |
| 4,000 natives by hash | 0.81 | **0.57** | 1.4 times |
| 2,000 `LoadResourceFile` | 191.0 | **138.4** | 1.4 times |
| 5,000 rounds of resource information | 40.85 | **30.95** | 1.3 times |
| 4,000 natives by name | 1.18 | **0.92** | 1.3 times |
| 25,000 `GetResourceState` | 4.52 | **3.69** | 1.2 times |
| Math in a loop | 1.36 | **1.14** | 1.2 times |
| 300 KVP searches | 3.29 | 3.32 | about the same |
| 3 `VerifyPasswordHash` | 284.7 | 289.4 | about the same |
| 25,000 `GetHashKey` | 2.95 | 3.03 | about the same |
| 1,000 `msgpack.unpack` | 7.41 | **4.51** | 1.6 times |
| 1,000 `GlobalState` reads | 7.94 | **5.72** | 1.4 times |
| 1,000 `TriggerEvent` | 21.49 | **17.60** | 1.2 times |
| 1,000 `json.decode` | 9.54 | 9.00 | about the same |
| 1,000 `TriggerClientEvent` | 7.34 | 7.14 | about the same |
| 1,000 `msgpack.pack` | 6.46 | 6.32 | about the same |
| 1,000 `json.encode` | **4.39** | 5.90 | 35% slower |

A game and other programs were open during the runs, and the two launch orders differed by up to 28%. Differences below about 10% mean nothing.

## Beta 51

Measured on January 1, 2027 on the same PC against the last build before the speed and memory work. These numbers come from another day than the tables above, so do not mix them.

| Memory | Before | Beta 51 |
| --- | ---: | ---: |
| 128 Lua resources | 81 MB | **61 MB** |
| 8 JavaScript resources | 136 MB | **115 MB** |
| Server with txAdmin, Fog of War and oxmysql, no players | 536 MB | **140 MB** |

| Lua, in ms | Before | Beta 51 | |
| --- | ---: | ---: | --- |
| 1,000 `msgpack.pack` | 4.89 | **1.56** | 3.1 times as fast |
| 1,000 `json.encode` | 5.29 | **1.88** | 2.8 times |
| 1,000 `TriggerClientEvent` | 5.77 | **2.24** | 2.6 times |
| 1,000 `json.decode` | 8.38 | **4.58** | 1.8 times |
| 1,000 `TriggerEvent` | 13.83 | **8.03** | 1.7 times |
| 300 KVP searches | 2.98 | **2.17** | 1.4 times |
| 1,000 `GlobalState` reads | 4.58 | **3.47** | 1.3 times |
| 1,000 `msgpack.unpack` | 3.59 | **2.78** | 1.3 times |
| 25,000 `GetHashKey` | 2.48 | **1.95** | 1.3 times |

The other Lua rows, the startup times and HTTP changed too little to count: by about 10% or less, or by less than two runs of the same build.

## How to repeat

You need Python with `psutil`, the original server in a folder of its own, and a license key in `CFX_BENCH_LICENSE_KEY`. Cfx refuses license checks after many starts in a short time (HTTP 429), so leave about a minute between the commands.

```powershell
python -B tools/benchmarks/stock_startup.py --stock $stock --rust $rust --output startup.json
python -B tools/benchmarks/server_benchmark.py --stock $stock --rust $rust --output first.json
python -B tools/benchmarks/server_benchmark.py --stock $stock --rust $rust --output second.json --reverse-order
```

Two builds of this server are compared with `python -B tools/benchmarks/rust_pair_benchmark.py result.json before.exe after.exe`. Report the losses with the wins.

Older results, also for player load and databases, are in the [Beta 42 version](https://github.com/Opus67-User/FxServer-Rust/blob/v0.1.0-beta.42/docs/benchmarks.md) of this page.
