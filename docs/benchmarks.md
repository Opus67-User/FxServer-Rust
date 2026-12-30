# Benchmarks

Local measurements with made-up workloads. They do not predict gameplay latency or how many players fit on a server. The results come from different PCs and builds, so compare only within a table.

## FXServer 38781 vs FxServer-Rust

Windows 11 x64, i7-13700H, Preview 15.

| Workload | FXServer | Rust |
| --- | ---: | ---: |
| Startup with 128 Lua resources | 1,150 ms | **518 ms** |
| HTTP requests, 8 open connections | 8,784/s | **12,761/s** |
| HTTP requests, 8 workers opening new connections | 26,992/s | **40,421/s** |

Rust finished 17 of 18 Lua workloads faster in both launch orders, with the same checksums. Times are medians of 18 batches.

| Lua workload | Stock ms | Rust ms | Lua workload | Stock ms | Rust ms |
| --- | ---: | ---: | --- | ---: | ---: |
| Arithmetic | 0.168 | 0.054 | KVP mutations | 14.840 | 8.183 |
| GetHashKey | 2.853 | 1.641 | KVP scan | 2.882 | 2.409 |
| GetConvarInt | 10.108 | 4.690 | Resource files | 143.608 | 104.110 |
| Resource state | 3.936 | 1.491 | Password check | 275.796 | 269.326 |
| Lua simulation | 1.263 | 0.849 | Implicit integer | 0.652 | 0.453 |
| Named natives | 1.089 | 0.619 | Explicit integer | 0.724 | 0.458 |
| Native hashes | 0.797 | 0.710 | KVP misses | 1.121 | 0.376 |
| Resource registry | 28.434 | 21.389 | Mutations and flush | 17.014 | 9.465 |
| KVP reads | 9.181 | 2.777 | Retained writes and flush | 9.081 | 5.805 |

HTTP handlers written in Lua, December 26, 2026, one short run each, in requests/s:

| Workload | Stock | Rust |
| --- | ---: | ---: |
| Lua handler, 8 connections | 6,961 | **13,721** |
| Lua handler, 8 workers on new connections | 5,572 | **6,819** |
| Lua handler reading a POST body, 8 connections | 8,747 | **11,116** |

- FXServer checked its license during startup. Rust ran without Escrow. txAdmin is not included.
- The first two tables were not repeated with the current release.
- With a Python client that opens 8 new connections at once, the winner changed with the launch order.

## Startup

Release builds, December 29, 2026, Windows 11, Ryzen 5 5500, SATA SSD, no players and no txAdmin. Time until the HTTP port is open, median of 5 runs. "Before" is Beta 32.

| Workload | Before | After |
| --- | ---: | ---: |
| 120 Lua resources | 1,008 ms | **889 ms** |
| 4 JavaScript resources, one of them OxMySQL | 652 ms | **453 ms** |
| 24 resources with stream files | 354 ms | **216 ms** |
| All of them together | 1,819 ms | **1,287 ms** |
| 21 real clothing packs with 25 GB, repeated start | 630 ms | **370 ms** |

The first start after a reboot reads from a cold disk and takes several seconds with large packs.

With txAdmin, on an i7-13700H without a license key:

| Time from launch | Cfx host | Rust |
| --- | ---: | ---: |
| First dashboard page | 8.48 s | **0.76 s** |
| Game server ready | 16.78 s | **0.93 s** |

A fresh Windows install took 12.5 s on a Ryzen 5 5500 until the game server was ready, and a restart 2.4 s. The download speed changes this.

## Stream files and restarts

December 29, 2026, same PC, release builds without LTO. Two generated resources with 6,600 stream files and 2.6 GB. "Before" is Beta 29 plus five later commits.

| Workload | Before | After |
| --- | ---: | ---: |
| First start, 2 runs each | 46.2 and 60.0 s | **1.2 and 5.7 s** |
| Space used in `.fxserver-stream-index-v1` | 2,641 MB | **1 MB** |
| `ensure` of the 2.4 GB resource on a running server | 17.5 s hitch | **no hitch** |
| A script starts a stopped 2 GB resource, `StartResource` | 2,202 ms hitch | **41 ms** |
| `ensure oxmysql`, 20 restarts after | 218 to 253 ms hitch | **95 to 117 ms** |
| 2,000 downloads, 1,000 files | **0.75 s** | 0.92 s (slower) |

Real packs with 25 GB are limited by the disk: one 5.4 GB pack took 35 s on the first start.

## Lua

December 29, 2026, Windows 11, Ryzen 5 5500, release builds, 86 resources, median of 6 launches. "Before" is Beta 32. The table is a player with 20 items and one `vector3`.

| Workload | Before | After |
| --- | ---: | ---: |
| `TriggerEvent` with the table | 71.4 µs | **22.1 µs** |
| `TriggerClientEvent` with the table | 36.8 µs | **7.9 µs** |
| `GlobalState` read of the table | 25.5 µs | **9.7 µs** |
| `json.encode` | 23.8 µs | **8.6 µs** |
| `json.decode` | 28.4 µs | **10.9 µs** |
| `msgpack.pack` | 34.4 µs | **6.9 µs** |
| `msgpack.unpack` | 25.0 µs | **8.3 µs** |
| 85 resources with 20 waiting threads each, CPU of one core | 16.3% | **7.2%** |

Exports, natives, KVP, files and single state values stayed within about 2%.

Obfuscated scripts run a small interpreter written in Lua. Three such interpreters became 23 to 28% faster on the same day, ordinary scripts 4%. The same work took 18 to 40 times less without the extra interpreter, so keep functions that run often out of the virtualization of the obfuscator.

## Database

OxMySQL 2.15.0, MariaDB 13.0 and Node 26.15 on one Windows 11 PC, December 28, 2026, median of three runs. Milliseconds until the Lua script has the answer.

| Work | Time |
| --- | ---: |
| `scalar` | 0.9 |
| `single` by primary key | 1.3 |
| `transaction` with 10 updates | 5.7 |
| `startTransaction` with 10 updates | 9.9 |
| 60 queries at once | 44.3 |
| 500 queries at once | 323.7 |
| 1,000 rows of about 260 bytes | 28.5 |
| 20,000 rows of about 260 bytes | 533.2 |

Other programs used about 45% of the PC. 20,000 rows block the server for about 0.27 seconds, so read large tables in parts.

## OneSync load

Synthetic players on loopback. No rendering, combat, voice, database or internet latency.

Linux, EPYC 9V45, four CPUs. Every movement, script reply and damage event arrived.

| Players | Group | Seconds | Lua p95 / p99 ms | CPU, % of one core |
| ---: | ---: | ---: | ---: | ---: |
| 256 | 64 | 15 | 22.2 / 68.5 | 41.3 |
| 500 | 16 | 15 | 5.0 / 11.1 | 37.5 |
| 1,000 | 16 | 60 | 11.9 / 22.7 | 67.7 |

Windows 11, 512 players in groups of 32, December 28, 2026, median of three 6-second runs. Time until an update arrives at the other players. Other programs used 17 to 33% of the PC.

| Load | p50 ms | p95 ms | CPU, % of one core |
| --- | ---: | ---: | ---: |
| Players only | 10.1 | 20.2 | 117.2 |
| 5 state bag keys per player and 1 per ped, one changes twice a second | 18.8 | 37.4 | 132.3 |
| 1,000 parked vehicles without an owner nearby | 11.5 | 20.9 | 129.5 |

`sv_syncThreads 4` lowered the p95 for 512 players from 16.1 to 9.2 ms and for 256 players from 9.5 to 5.5 ms. Servers with 64 players do not change.

## Fog of War

Simulated players on the real map, Windows 11, release build without LTO. The server ticks every 20 ms and gets a position every 60 ms.

Peeks from standstill, December 30, 2026, 320 per case. "Late" means that the player came into view before the server sent them.

| | Before | After |
| --- | ---: | ---: |
| Target sprints out: late | 18% | **11%** |
| Observer sprints out: late | 24% | **14%** |
| Target drives out: late | 11% | **6%** |
| Tick time, 32 sprinting players | **1.10 ms** | 1.31 ms (slower) |
| Tick time, 128 sprinting players | **3.6 ms** | 4.25 ms (slower) |
| Tick time, 128 standing players | 0.83 ms | 0.83 ms |
| Hidden pairs that are sent anyway, 32 sprinting players | **29.6%** | 30.4% |

With 128 standing players, 3.4% of the hidden pairs are sent. A player who stands right behind a corner can come into view before the first new position reaches the server. No prediction can prevent that.

## Memory

| Measurement | Result |
| --- | ---: |
| 128 Lua resources, unique memory, Ryzen 5 5500 | 57.4 MiB |
| 120 Lua resources, peak | 150 MB |
| 24 resources with stream files, peak | 248 MB |

## How to repeat

Build each revision with `cargo build --release --locked` and keep the two executables as `before.exe` and `after.exe`. The drivers need Python, and some need `psutil` or Node.

```powershell
python -B tools/benchmarks/rust_pair_benchmark.py forward.json before.exe after.exe
python -B tools/benchmarks/resource_startup.py startup.json before.exe after.exe --cases lua128 --process-memory
python -B tools/benchmarks/http_stability.py http.json before.exe after.exe --established
python -B tools/benchmarks/fog_of_war.py fog.json before.exe after.exe --raw raw\fog-of-war.bin --packed packed\fog-of-war.bin --dictionary onesync-dictionary.bin --rounds 3
python -B tools/benchmarks/portable_install.py install.json current\FXServer.exe --previous previous\FXServer.exe --rounds 3
```

For the stock comparison, use the original 38781 binary and set `CFX_BENCH_LICENSE_KEY` to a private key.

```powershell
python -B tools/benchmarks/stock_startup.py --stock $stock --rust $rust --output startup.json
python -B tools/benchmarks/server_benchmark.py --stock $stock --rust $rust --output base.json
```

Player load, with `FX_ONESYNC_DICTIONARY` set to the absolute path of `onesync-dictionary.bin`:

```powershell
$env:LOAD_PLAYERS = '256'
$env:LOAD_GROUP = '16'
$env:LOAD_SECONDS = '15'
$env:LOAD_WALK = '1'
$env:LOAD_WORKERS = '4'
cargo test --release --locked --test server_administration active_onesync_streaming -- --ignored --nocapture
```

Fog of War, with `FX_FOG_ROOT` set to a folder with both map files:

```sh
cargo test --release --locked --bin fxserver-rust players_profile -- --ignored --nocapture
```

Run both launch orders and report the losses with the wins. The [older results](https://github.com/Opus67-User/FxServer-Rust/blob/v0.1.0-beta.42/docs/benchmarks.md) are in the Beta 42 version of this page.
