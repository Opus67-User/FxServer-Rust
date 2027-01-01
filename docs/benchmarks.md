# Benchmarks

Beta 55 against the original Windows FXServer 38790, measured on January 1, 2027 on one PC: Windows 11, i7-13700H, 32 GB. Both servers got the same resources and ran on localhost. The numbers do not predict gameplay latency or how many players fit on a server.

## Startup and memory

Time until all resources run and the server answers. Median of 5 starts.

| Workload | FXServer | Rust |
| --- | ---: | ---: |
| 128 Lua resources | 947 ms | **340 ms** |
| 8 JavaScript resources | 1,602 ms | **535 ms** |
| 4 resources with 2,000 stream files and 1 GB, first start | 5.87 s | **0.45 s** |
| The same, second start | 2,051 ms | **215 ms** |
| Memory with 128 Lua resources | 134 MB | **59 MB** |
| Memory with 8 JavaScript resources | 104 MB | **86 MB** |

JavaScript resources share one Node.js process. Each still has its own thread and memory.

FXServer also checks its license online during the start. Rust ran in Local mode without that check.

## HTTP

Requests for `/dynamic.json`, median of both launch orders.

| Connections | FXServer | Rust | FXServer p95 | Rust p95 |
| --- | ---: | ---: | ---: | ---: |
| 1 open connection | 1,006/s | **13,262/s** | 6.9 ms | 0.2 ms |
| 8 open connections | 9,032/s | **15,039/s** | 1.7 ms | 1.0 ms |
| 32 open connections | 9,168/s | **10,226/s** | 6.8 ms | 6.0 ms |
| 1 worker, a new connection for each request | 184/s | **261/s** | 15.9 ms | 15.7 ms |
| 8 workers, a new connection for each request | **3,606/s** | 3,432/s | 10.9 ms | 9.9 ms |
| 32 workers, a new connection for each request | 5,146/s | **5,776/s** | 16.7 ms | 8.3 ms |

The rows with new connections were measured with a client written in Python and vary a lot between runs.

## Lua

Median of both launch orders, in ms. Lower is better. JSON, MessagePack, events and `GlobalState` use a player with a `vector3` and 20 items.

| Workload | FXServer | Rust | |
| --- | ---: | ---: | --- |
| 1,000 `msgpack.pack` | 6.59 | **1.61** | 4.1 times as fast |
| 1,000 `TriggerClientEvent` | 7.50 | **2.21** | 3.4 times as fast |
| 15,000 KVP reads | 11.34 | **3.93** | 2.9 times as fast |
| 1,000 `TriggerEvent` | 21.38 | **8.52** | 2.5 times as fast |
| 1,000 `msgpack.unpack` | 7.15 | **3.01** | 2.4 times as fast |
| 1,000 `GlobalState` reads | 7.83 | **3.39** | 2.3 times as fast |
| 1,000 `json.encode` | 4.46 | **2.05** | 2.2 times as fast |
| 25,000 `GetConvarInt` | 11.76 | **5.70** | 2.1 times as fast |
| 2,000 KVP changes without saving | 19.83 | **9.83** | 2.0 times as fast |
| 2,000 `LoadResourceFile` | 229.7 | **126.3** | 1.8 times as fast |
| 4,000 natives by hash | 0.79 | **0.48** | 1.7 times as fast |
| 300 KVP searches | 3.71 | **2.26** | 1.6 times as fast |
| 1,000 `json.decode` | 8.51 | **5.19** | 1.6 times as fast |
| 4,000 natives by name | 1.28 | **0.80** | 1.6 times as fast |
| 25,000 `GetHashKey` | 3.08 | **2.01** | 1.5 times as fast |
| 25,000 `GetResourceState` | 4.64 | **3.20** | 1.4 times as fast |
| 5,000 rounds of resource information | 38.13 | **26.95** | 1.4 times as fast |
| Math in a loop | 1.33 | **1.01** | 1.3 times as fast |
| 3 `VerifyPasswordHash` | 306.3 | 314.4 | about the same |

Rust was faster in both launch orders, except for `VerifyPasswordHash`. Requests from 8 workers with new connections changed sides between the orders. A second math loop of only 0.15 ms is too short to compare.

## Single calls

Nanoseconds for one call, measured on the same PC against FXServer 38781: best of 3 starts, OneSync on, 101 server vehicles, no players. Differences below 20% can be noise.

| Call | FXServer | Beta 54 | Beta 55 |
| --- | ---: | ---: | ---: |
| `GetEntityCoords` | 94 | 426 | **93** |
| `GetEntityRotation` | 130 | 350 | **93** |
| `GetEntityHealth` | 87 | 139 | 92 |
| `GetVehicleColours` | 111 | 2,373 | 141 |
| `GetPedInVehicleSeat` | 105 | 304 | **101** |
| Distance between an entity and a point | 138 | 1,101 | 154 |
| `IsPointInsideColshape` | 65 | 475 | 147 |
| `GlobalState` read, number | 446 | 318 | **235** |
| `Entity(x).state` read, number | 978 | 1,016 | **771** |
| `TriggerEvent` with a number | 4,005 | 6,150 | **3,498** |
| Export with two numbers | 4,631 | 4,604 | **3,769** |
| `json.decode` of a player | 7,031 | 7,104 | **4,721** |
| `GetResourceMetadata` | 240 | 670 | 443 |
| `LoadResourceFile` | 80,828 | 70,031 | **59,250** |
| `SaveResourceFile` | 76,000 | 181,125 | 103,562 |
| `io.open` and read | 47,266 | 218,156 | 111,594 |

Of 93 calls 61 are faster than on FXServer, 38 were with Beta 54.

Time for one server tick with 200 players and 3,000 entities, without sending, on one core: 9.4 ms instead of 11.5 ms, and 22.9 ms instead of 30.2 ms when all stand together. Eight JavaScript resources with `setTick` need about 45% less CPU time.

## How to repeat

You need Python with `psutil`, the original server in a folder of its own, and a license key in `CFX_BENCH_LICENSE_KEY`. Cfx refuses license checks after many starts in a short time (HTTP 429), so leave about a minute between the commands.

```powershell
python -B tools/benchmarks/stock_startup.py --stock $stock --rust $rust --output startup.json
python -B tools/benchmarks/server_benchmark.py --stock $stock --rust $rust --output first.json
python -B tools/benchmarks/server_benchmark.py --stock $stock --rust $rust --output second.json --reverse-order
```

Two builds of this server are compared with `python -B tools/benchmarks/rust_pair_benchmark.py result.json before.exe after.exe`. Report the losses with the wins.

Older results, also for player load and databases, are in the [Beta 42 version](https://github.com/Opus67-User/FxServer-Rust/blob/v0.1.0-beta.42/docs/benchmarks.md) of this page.
