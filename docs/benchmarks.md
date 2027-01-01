# Benchmarks

Beta 52 against the original Windows FXServer 38790, measured on January 1, 2027 on one PC: Windows 11, i7-13700H, 32 GB. Both servers got the same resources and ran on localhost. The numbers do not predict gameplay latency or how many players fit on a server.

## Startup and memory

Time until all resources run and the server answers. Median of 5 starts, and of 2 starts for the rows with stream files.

| Workload | FXServer | Rust |
| --- | ---: | ---: |
| 128 Lua resources | 1,538 ms | **571 ms** |
| 8 JavaScript resources | 1,331 ms | **527 ms** |
| 4 resources with 2,000 stream files and 1 GB, first start | 4.56 s | **0.33 s** |
| The same, second start | 1,428 ms | **160 ms** |
| Memory with 128 Lua resources | 133 MB | **61 MB** |
| Memory with 8 JavaScript resources | 106 MB | **84 MB** |

The JavaScript memory was measured again after Beta 52, when these resources began to share one Node.js process. Each still has its own thread and memory. With Beta 52 they needed 114 MB.

FXServer also checks its license online during the start. Rust ran in Local mode without that check.

## HTTP

Requests for `/dynamic.json`, median of both launch orders.

| Connections | FXServer | Rust | FXServer p95 | Rust p95 |
| --- | ---: | ---: | ---: | ---: |
| 1 open connection | 973/s | **16,219/s** | 13.3 ms | 0.1 ms |
| 8 open connections | 9,102/s | **14,509/s** | 1.7 ms | 1.1 ms |
| 32 open connections | 8,111/s | **11,983/s** | 9.4 ms | 5.8 ms |
| 1 worker, a new connection for each request | 601/s | **675/s** | 8.5 ms | 8.6 ms |
| 8 workers, a new connection for each request | 3,680/s | **4,118/s** | 2.9 ms | 2.1 ms |
| 32 workers, a new connection for each request | 3,684/s | **5,002/s** | 13.9 ms | 12.8 ms |

The rows with new connections were measured with a client written in Python and vary a lot between runs.

## Lua

Median of both launch orders, in ms. Lower is better. JSON, MessagePack, events and `GlobalState` use a player with a `vector3` and 20 items.

| Workload | FXServer | Rust | |
| --- | ---: | ---: | --- |
| 1,000 `msgpack.pack` | 5.66 | **1.77** | 3.2 times as fast |
| 1,000 `TriggerClientEvent` | 6.79 | **2.62** | 2.6 times as fast |
| 15,000 KVP reads | 9.49 | **3.84** | 2.5 times as fast |
| 1,000 `msgpack.unpack` | 6.69 | **3.01** | 2.2 times as fast |
| 1,000 `TriggerEvent` | 18.28 | **8.50** | 2.2 times as fast |
| 1,000 `GlobalState` reads | 7.41 | **3.68** | 2.0 times as fast |
| 1,000 `json.encode` | 4.09 | **2.04** | 2.0 times as fast |
| 25,000 `GetConvarInt` | 10.62 | **5.55** | 1.9 times as fast |
| 2,000 KVP changes without saving | 16.68 | **9.82** | 1.7 times as fast |
| 1,000 `json.decode` | 7.84 | **5.02** | 1.6 times as fast |
| 4,000 natives by hash | 0.76 | **0.52** | 1.5 times as fast |
| 25,000 `GetHashKey` | 2.94 | **2.02** | 1.5 times as fast |
| 4,000 natives by name | 1.14 | **0.79** | 1.4 times as fast |
| 5,000 rounds of resource information | 35.26 | **24.47** | 1.4 times as fast |
| 300 KVP searches | 3.24 | **2.28** | 1.4 times as fast |
| 2,000 `LoadResourceFile` | 182.1 | **136.0** | 1.3 times as fast |
| 25,000 `GetResourceState` | 4.03 | **3.02** | 1.3 times as fast |
| Math in a loop | 1.28 | **1.04** | 1.2 times as fast |
| 3 `VerifyPasswordHash` | 252.7 | 268.5 | about the same |

Other programs were open during the runs. Rust was faster in both launch orders, except for `GetHashKey` and `LoadResourceFile`, which changed sides, and `VerifyPasswordHash`. A second math loop of only 0.15 ms is too short to compare.

## How to repeat

You need Python with `psutil`, the original server in a folder of its own, and a license key in `CFX_BENCH_LICENSE_KEY`. Cfx refuses license checks after many starts in a short time (HTTP 429), so leave about a minute between the commands.

```powershell
python -B tools/benchmarks/stock_startup.py --stock $stock --rust $rust --output startup.json
python -B tools/benchmarks/server_benchmark.py --stock $stock --rust $rust --output first.json
python -B tools/benchmarks/server_benchmark.py --stock $stock --rust $rust --output second.json --reverse-order
```

Two builds of this server are compared with `python -B tools/benchmarks/rust_pair_benchmark.py result.json before.exe after.exe`. Report the losses with the wins.

Older results, also for player load and databases, are in the [Beta 42 version](https://github.com/Opus67-User/FxServer-Rust/blob/v0.1.0-beta.42/docs/benchmarks.md) of this page.
