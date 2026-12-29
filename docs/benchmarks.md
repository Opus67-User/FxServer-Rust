# Benchmarks

Local measurements from synthetic workloads. They do not predict gameplay latency or player capacity.

## Results at a glance

| Result | Before or FXServer | Rust or after |
| --- | ---: | ---: |
| Startup, 128 Lua resources (stock vs Rust) | 1,150 ms | **518 ms** |
| HTTP, 8 keep-alive workers (stock vs Rust) | 8,784/s | **12,761/s** |
| HTTP, 8 workers on new connections (stock vs Rust) | 26,992/s | **40,421/s** |
| Ready, 512 manifests with one script list (Rust) | 78.23 ms | **28.97 ms** |
| 10,000 sleeping Node timers (Rust) | 1,230.97 ms | **198.47 ms** |
| ESX process tree, unique memory (Rust) | 162.26 MiB | **143.92 MiB** |
| Fresh install, game ready (Rust package 38790) | | 12,484 ms |

The rows come from different PCs and builds. Each section gives the conditions.

## FXServer 38781 vs FxServer-Rust

Windows 11 x64, i7-13700H, Preview 15.

With 128 Lua resources, the median time to all startup markers and a valid `/dynamic.json` was 1,150 ms on stock and 518 ms on Rust (−54.9%). Rust was first in all five pairs.

Rust finished 17 of 18 Lua workloads faster in both launch orders. All checksums matched. Times are medians over 18 batches.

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

Loopback HTTP, median of 14 rounds. Each cell is requests/s and p95 in ms.

| HTTP workers | Stock | Rust |
| --- | ---: | ---: |
| Keep-alive × 1 | 663 / 12.46 | 7,447 / 0.19 |
| Keep-alive × 8 | 8,784 / 1.87 | 12,761 / 1.28 |
| Keep-alive × 32 | 9,894 / 6.63 | 12,061 / 5.23 |
| New TCP × 1 | 82 / 16.85 | 86 / 16.81 |
| New TCP × 8 | 5,193 / 1.83 | 5,655 / 1.77 |
| New TCP × 32 | 7,425 / 6.54 | 7,695 / 6.20 |

A separate native client opening new connections with 8 workers measured 26,992 → 40,421 requests/s, p95 349 → 253 µs. Rust won all 24 pairs.

**Caveats**

- Stock authenticated its license during startup. Rust ran standalone without Escrow. txAdmin is excluded.
- The build is Preview 15, not the current release.
- Stock closed some keep-alive connections.
- With the Python client, New TCP × 8 changed direction with launch order (5,338 → 4,022 and 5,176 → 6,348 requests/s).

### Player updates on several cores

Rust `7d357b88` against the build with `sv_syncThreads 4`. Synthetic players on loopback, Windows 11, release builds, median of three 6-second runs in alternating order. The load generator ran on the same PC.

| Players (group size) | Updates sent | p95 ms | p99 ms | CPU, % of one core |
| --- | ---: | ---: | ---: | ---: |
| 64 (32) | 238,080 → 238,080 | 2.1 → 2.1 | 3.3 → 3.2 | 16.7 → 17.2 |
| 128 (32) | 475,913 → 476,152 | 4.6 → 4.2 | 5.7 → 5.5 | 38.0 → 34.2 |
| 256 (64) | 1,231,767 → 1,235,356 | 9.5 → 5.5 | 10.8 → 6.7 | 62.8 → 63.2 |
| 512 (32) | 1,615,485 → 1,904,232 | 16.1 → 9.2 | 17.3 → 10.4 | 88.3 → 90.3 |

One run with 256 players had a p99 of 35.6 ms. Small servers do not change. Memory, idle CPU and startup stayed the same.

### Full servers with state bags and parked vehicles

December 28, 2026, `3b177c40` against `ddf26d23`. 512 synthetic players in groups of 32 on loopback, Windows 11, release builds, median of three 6-second runs in alternating order. Values are for updates between players.

| Load | Updates sent | p50 ms | p95 ms | CPU, % of one core |
| --- | ---: | ---: | ---: | ---: |
| Players only | 1,889,646 → 1,887,425 | 10.9 → 10.1 | 20.3 → 20.2 | 124.8 → 117.2 |
| 5 state bag keys per player and 1 per ped, one changes twice a second | 265,942 → 1,721,168 | 127.0 → 18.8 | 279.8 → 37.4 | 107.0 → 132.3 |
| 1,000 parked vehicles without an owner nearby | 1,713,956 → 1,890,384 | 20.9 → 11.5 | 42.5 → 20.9 | 124.6 → 129.5 |

- Other programs used 17 to 33% of the PC during these runs, so compare only within a row. On a quiet PC the p95 values were 144 → 13.9 ms with state bags and 34.7 → 15.4 ms with vehicles, measured with an earlier build of the same change.
- More CPU goes with more delivered updates.
- State bags are now looked up only for entities that the player can see, and new owners only among nearby players.
- The two extra loads are changed copies of the load test and are not part of the repository.

### Database

December 28, 2026, `4968a182` with its own OxMySQL host against the change that runs OxMySQL from its own files. OxMySQL 2.15.0, MariaDB 13.0 and Node 26.15 on the same Windows 11 PC, release builds without LTO, median of three runs in alternating order. Values are milliseconds until the Lua script has the answer.

| Work | Before | After |
| --- | ---: | ---: |
| `scalar` | 17.4 | 0.9 |
| `single` by primary key | 17.4 | 1.3 |
| `transaction` with 10 updates | 17.5 | 5.7 |
| `startTransaction` with 10 updates | 209.8 | 9.9 |
| 60 queries at once | 38.0 | 44.3 |
| 500 queries at once | failed above 64 | 323.7 |
| 1,000 rows of about 260 bytes | 44.6 | 28.5 |
| 20,000 rows of about 260 bytes | refused | 533.2 |

- Other programs used about 45% of the PC.
- The server used to look for answers every 15 ms. Now Node.js wakes it. Ten JavaScript resources that only keep a socket open used 5 to 6% of one core before and about 1% after, server and Node.js together.
- A call from Lua to JavaScript became slower, from about 0.13 to 0.15 ms.
- 20,000 rows block the server for about 0.27 seconds. Read large tables in parts.

### Lua HTTP handlers and outgoing requests

December 26, 2026, the same PC, stock 38781 against the current `dev` build, one short run each. Values are requests/s, higher is better.

| Workload | Stock | Rust before | Rust |
| --- | ---: | ---: | ---: |
| `/info.json`, 8 connections | 11,812 | | 17,677 |
| Lua handler, 8 connections | 6,961 | | 13,721 |
| Lua handler, 8 workers on new connections | 5,572 | | 6,819 |
| Lua handler reading a POST body, 8 connections | 8,747 | 306 | 11,116 |

- A POST body used to wait for the next script tick. It is now delivered when it arrives.
- 200 `PerformHttpRequest` calls at once took about 110 ms on stock and 90 ms on Rust. Before, calls above 64 failed. At most 100 run at the same time and the rest wait.
- 100 sequential calls to a server that delays each new connection by 60 ms took 5.5 s on stock and under 0.1 s on Rust, which keeps connections open.

## Windows release build and heap

Compares `1b9342ec` with a build that uses fat LTO, one codegen unit, the Windows Segment Heap ([fxserver.manifest](../fxserver.manifest)) and no Lua memory limit while the server registers its own natives. Windows 11, Ryzen 5 5500, Rust 1.100.1, no players or txAdmin.

| Workload | Before | After | Better pairs |
| --- | ---: | ---: | ---: |
| Unique memory, 128 Lua resources | 64.37 MiB | **57.44 MiB** | 16/16 |
| Private memory, 128 Lua resources | 67.36 MiB | **58.48 MiB** | 16/16 |
| Ready, 128 Lua resources | 469.2 ms | **419.2 ms** | 16/16 |
| 100 resource restarts, median of 8 runs | 249.5 ms | **208.2 ms** | |
| Named natives, 50,000 iterations | 67.38 ms | **63.87 ms** | 108/108 |
| Native hashes, 50,000 iterations | 80.08 ms | **76.86 ms** | 108/108 |
| GetConvarInt, 50,000 calls | 11.62 ms | **10.59 ms** | 108/108 |

- An earlier revision used 0.5 to 0.6 MiB more unique memory with 64 open HTTP connections on the Segment Heap. A server with few resources may not save memory.
- Keep LTO and the `.luavm` section in the [vendored Lua](../vendor/lua-src/README.md) together. LTO without the section slowed one integer loop by 32%, and the section without LTO slowed `GetHashKey` by 11%.
- LTO makes release builds slower to compile. A smaller V8 semi-space saved memory in busy Node workers but slowed heavy allocation, so it is not used.

Repeat with `resource_startup.py memory.json before.exe update.exe --cases lua128 --rounds 8 --process-memory`, then swap the executables. The Lua batches ran on logical CPUs 6, 8 and 10.

## Startup

| Change (Rust before → after) | Result | Host |
| --- | ---: | --- |
| Manifest with one script list, 512 resources | 78.23 → 28.97 ms | Linux, EPYC 9V74 |
| Manifest with a Lua variable, 512 resources | 80.13 → 86.81 ms (slower) | Linux, EPYC 9V74 |
| `direct512` startup | 347.87 → 292.53 ms | Windows, Ryzen 5 5500 |
| 512 dynamic manifests, repeat run | 297.51 → 303.44 ms (slower) | Windows, Ryzen 5 5500 |
| Node 22, one script, repeat start | 627.4 → 436.6 ms | Windows, Ryzen 5 5500 |
| 1,024-file archive, ready | 434.8 → 308.4 ms | Windows, Ryzen 5 5500 |

A first Node start did not improve. Node 26 went from 658.1 to 675.7 ms.

### December 27, 2026

Windows 11, 12 logical processors, release builds, one PC. 150 Lua resources in 8 categories, each with 6 client scripts, a page with 4 files of 60 KB, a config file and one library shared by all. Time from launch to the open UDP port, median of 7 runs, two rounds. No players and no txAdmin.

| Workload | Before | After |
| --- | ---: | ---: |
| 150 resources, `cache` folder kept | 1,621 to 1,630 ms | **1,023 to 1,041 ms** |
| 150 resources, `cache` folder removed (5 runs) | 1,673 ms | **1,012 ms** |
| txAdmin panel ready, Node 22.23.3 without the Rust launcher (5 runs, two rounds) | 976 to 977 ms | **759 to 799 ms** |

- Client and script files are opened once instead of three times.
- The client package is built while the server scripts of the same resource start. If a script writes a file, calls Node.js or C#, or registers an asset, it is built again afterwards.
- A Lua file that several resources load is compiled once.
- Large packages move to temporary files in the background.
- txAdmin checks every 15 ms instead of 150 ms whether it is ready. Its compiled code is kept in `txRuntime/node-cache`, which can be deleted at any time.
- The `onResourceStart` handlers of all running resources took about 240 ms of the total. They run in the original scheduler and did not change.

### December 29, 2026

Windows 11, Ryzen 5 5500, SATA SSD, release builds, Node 26.15. Time from launch to the open HTTP port, median of 5 runs in alternating order. No players and no txAdmin. "Before" is Beta 32.

| Workload | Before | After |
| --- | ---: | ---: |
| 120 Lua resources | 1,008 ms | **889 ms** |
| 4 JavaScript resources, one of them OxMySQL | 652 ms | **453 ms** |
| 24 resources with stream files | 354 ms | **216 ms** |
| All of them together | 1,819 ms | **1,287 ms** |
| 21 real clothing packs with 25 GB, repeated start | 630 ms | **370 ms** |
| All of them together, limited to 2 cores (4 runs) | 1,762 ms | **1,419 ms** |
| All of them together, limited to 1 core with 2 threads (3 runs) | 1,973 ms | **1,814 ms** |

- Before, each start launched one more Node.js process only to ask which permissions it supports, and then started the Node.js processes one after the other. The answer is now saved, and the processes start side by side.
- Up to 8 resources have their stream files read ahead, and up to 3 scripts are compiled ahead. The results are used only when the files are still the same.
- The first start after a reboot reads from a cold disk cache and takes several seconds with large packs. It was not measured before and after.
- Peak memory was 154 → 150 MB with the Lua resources and 233 → 248 MB with the stream files, measured with an earlier build.

### Stream files

December 29, 2026. Windows 11, Ryzen 5 5500, SATA SSD, release builds without LTO, no players. Two generated resources with 6,600 stream files and 2.6 GB. "Before" is Beta 29 plus five later commits.

| Workload | Before | After |
| --- | ---: | ---: |
| First start, 2 runs each | 46.2 and 60.0 s | **1.2 and 5.7 s** |
| First start after the update, with the old copies | | 0.2 s |
| Files in `.fxserver-stream-index-v1` | 2,641 MB | **1 MB** |
| `ensure` of the 2.4 GB resource on a running server | 17.5 s hitch | **no hitch** |
| `ensure` of the 240 MB resource on a running server | up to 10.4 s hitch | **no hitch** |
| 2,000 downloads, 1,000 files | 0.75 s | 0.92 s |

- Before, the server copied every stream file into its cache. Now it only reads the files for their checksums and sends the originals. Background packaging removed the hitches of `ensure`.
- Downloads open the original file each time, which takes about 0.1 to 0.4 ms more per request.
- With 25 GB of real clothing packs, the disk is the limit. One 5.4 GB pack took 144 s before and 35 s after. Later starts with all 21 packs took 2.8 to 9.8 s.
- While the large resource was read, 1,168 UDP status requests were answered within 0.5 ms.

### Restarts on a running server

December 29, 2026, same PC and build type, OxMySQL 2.15.0 without a database, 80 Lua resources, Node 26.15. The time is the longest gap in the server loop. FXServer and this server warn above 150 ms.

| Workload | Before | After |
| --- | ---: | ---: |
| `ensure oxmysql`, 20 restarts after | 218 to 253 ms | **95 to 117 ms** |
| A script starts a stopped 2 GB resource, `StartResource` | 2,202 ms | **41 ms** |
| A script starts a stopped resource with 400 small stream files | 2,114 ms | **79 ms** |

- The new Node.js process starts, compiles the scripts and gets its native names while the old one still runs. Running the OxMySQL script takes about half of the remaining time. Compiling everything ahead uses about 3 MB more memory after such a restart.
- The stream files of stopped resources are read in the background after the server starts. Before that is done, `StartResource` takes as long as before.

## HTTP and downloads

| Workload (Rust before → after) | Result | Host |
| --- | ---: | --- |
| New TCP, 8 workers, requests/s | 36,736 → 39,635 | i7-13700H |
| New TCP, 32 workers, requests/s | 37,833 → 44,539 | i7-13700H |
| One 32 MiB download, 240 pairs | 62.95 → 50.78 ms | Ryzen 5 5500 |
| 128 files totaling 32 MiB, 240 pairs | 54.79 → 51.60 ms | Ryzen 5 5500 |
| Four parallel downloads, 360 pairs | 41.88 → 41.68 ms | Ryzen 5 5500 |
| Configuration with 4,096 entries | 0.494 → 0.330 ms | Ryzen 5 5500 |
| Filtered configuration, 512 names of 512 packages | 798.5 → 430.5 µs | EPYC 9V74 |

Losses and limits:

- Single-worker new TCP fell from 653 to 555 requests/s in the December 15 final run.
- Eight copies of one file read less data, but four different files over new connections took 6.3% longer.
- Filtered configurations with few names showed no consistent gain.
- On Windows, the Python client can wait about 15 ms inside `connect`, even against a plain Python listener. Use the Rust driver `tcp_phases.py` to compare servers.

## Lua

Latest paired run, December 25, 2026, one Windows PC, times in ms.

| Workload | Before | After |
| --- | ---: | ---: |
| Named natives | 0.621 | 0.555 |
| Hashed natives | 0.690 | 0.671 |
| Resource state | 1.225 | 1.195 |
| Registry | 16.145 | 17.008 |
| KVP writes | 9.152 | 8.624 |
| Files | 129.553 | 135.063 |

Registry and files were 5% and 4% slower. It is a single comparison, so no speedup is claimed. Keep-alive HTTP with 32 connections stayed at 15,012 → 15,014 requests/s.

### Events, JSON and waiting threads

December 29, 2026. Windows 11, Ryzen 5 5500, release builds, 86 resources, median of 6 launches in alternating order. "Before" is Beta 32. The table is a player with 20 items and one `vector3`.

| Workload | Before | After |
| --- | ---: | ---: |
| `TriggerEvent` with the table | 71.4 µs | **22.1 µs** |
| `TriggerClientEvent` with the table | 36.8 µs | **7.9 µs** |
| `GlobalState` read of the table | 25.5 µs | **9.7 µs** |
| `json.encode` | 23.8 µs | **8.6 µs** |
| `json.decode` | 28.4 µs | **10.9 µs** |
| `msgpack.pack` | 34.4 µs | **6.9 µs** |
| `msgpack.unpack` | 25.0 µs | **8.3 µs** |
| One `Wait` in a loop, CPU cycles | 7,262 | **1,552** |
| 85 resources with 20 waiting threads each, CPU of one core | 16.3% | **7.2%** |

- One vector, function or metatable in a table used to send the whole table through the slower general code. Now only that value goes there.
- On Windows, every `Wait` and every error in Lua unwound all frames of the call. The [Lua changes](../vendor/lua-src/README.md) explain why that is not needed.
- Exports, natives, KVP, files and single state values stayed within about 2%. `IsPrincipalAceAllowed` went from 0.45 to 0.47 µs, although its code did not change.
- 256 and 512 synthetic players got the same number of updates with the same delays and CPU use.

### Obfuscated scripts

December 29, 2026. Windows 11, Ryzen 5 5500, release builds without LTO, best of nine rounds inside the server. Obfuscators such as Luraph turn a script into data for a small interpreter written in Lua. These are three interpreters written for this test, not the output of an obfuscator.

| Workload | Before | After |
| --- | ---: | ---: |
| Interpreter with its code in upvalues | 314 ms | **227 ms** |
| Interpreter with its code in local tables | 294 ms | **226 ms** |
| Interpreter with one table per instruction | 304 ms | **230 ms** |
| Ordinary scripts: methods, player tables, strings, sorting, closures, loops | 153 ms | **147 ms** |

- The same work took 18 to 40 times less without the extra interpreter, so functions that run often should stay out of the virtualization of the obfuscator.
- Compiler version and flags changed 1 to 3%, and other garbage collector settings did not help. A 1.1 MB script parses in 18 ms.

Reopening a KVP search after overwriting one key went from 20.131 to 2.346 ms (EPYC 9V74). Full prefix scans got slower there, 2.964 → 3.146 ms.

## Memory

| Measurement (Rust before → after) | Result | Host |
| --- | ---: | --- |
| Lua heap per resource | 366,906 → 357,065 bytes | Ryzen 5 5500 |
| 128 Lua resources, unique memory | 61.92 → 60.48 MiB | Ryzen 5 5500 |
| 64 connections after 60,000-byte headers, unique memory | 7.68 → 5.21 MiB | Ryzen 5 5500 |
| ESX with clothing packs, sum of working sets | 362.96 → 284.41 MiB | Windows |
| 80 Lua resources and 5 Node workers, unique memory | 190.21 → 127.85 MiB | Windows |

Large archives are mapped from temporary files. This needs extra disk space. In one series the stream download batch slowed from 28.024 to 33.021 ms.

## OneSync load

Synthetic ENet peers on loopback. No rendering, combat, voice, database or internet latency.

Linux, EPYC 9V45, four-CPU quota. Every movement, script reply and damage event arrived with no socket drops.

| Players | Group | Seconds | Lua p95 / p99 ms | CPU, % of one core |
| ---: | ---: | ---: | ---: | ---: |
| 256 | 64 | 15 | 22.2 / 68.5 | 41.3 |
| 500 | 16 | 15 | 5.0 / 11.1 | 37.5 |
| 1,000 | 16 | 60 | 11.9 / 22.7 | 67.7 |

Windows, i7-13700H, one hour with 32 players in one area: CPU rose from 8.3% to 19.5% and Lua p99 from 3.5 to 3.9 ms with the newer build. Other jobs ran at the same time, and short controls left the CPU cost unresolved.

Routing-bucket indexing was tested as a prototype and is not in the current spatial index. With 1,000 players in 100 buckets it cut a replication pass from 48.66 to 2.96 ms. It also sent more data and was never checked with real clients.

Fog of War has its own [measurements](fog-of-war.md).

### Vehicle replay

Set `FX_ONESYNC_DICTIONARY` to the absolute path of the pinned dictionary.

```sh
export LOAD_PLAYERS=256 LOAD_GROUP=16 LOAD_SECONDS=8 LOAD_VEHICLES=1
cargo test --release --locked --test server_administration active_onesync_load -- --ignored --nocapture
LOAD_WALK=1 LOAD_WORKERS=4 cargo test --release --locked --test server_administration active_onesync_streaming -- --ignored --nocapture
cargo test --release --locked --bin fxserver-rust only_removals_newer_than_the_vehicle_update_reach_observers
```

### Reproduce the mixed load

```powershell
$env:FX_ONESYNC_DICTIONARY = (Resolve-Path .\onesync-dictionary.bin).Path
$env:LOAD_PLAYERS = '32'
$env:LOAD_GROUP = '32'
$env:LOAD_SECONDS = '3600'
$env:LOAD_REJOIN_SECONDS = '60'
$env:LOAD_WALK = '1'
$env:LOAD_WORKERS = '4'
$env:LOAD_DOWNLOAD_ROUNDS = '12'
cargo test --release --locked --test server_administration active_onesync_streaming -- --ignored --nocapture
```

## txAdmin and installation

Five warm launches, i7-13700H, build `3194ccad1`, local profile without a license key.

| Time from launch | Cfx host | Rust with Node 22 |
| --- | ---: | ---: |
| First dashboard page | 8.48 s | 0.76 s |
| Game server ready | 16.78 s | 0.93 s |

Windows package on a Ryzen 5 5500, median of three rounds. Times in ms.

| Run | Setup | Panel ready | Game ready |
| --- | ---: | ---: | ---: |
| Fresh install, 38790 | 5,930 | 11,922 | 12,484 |
| Restart, 38790 | 180 | 2,281 | 2,422 |
| Upgrade 38781 → 38790 | 4,520 | 9,313 | 9,797 |

Download speed changes these times. Three setup workers are the default. Two workers were not clearly worse.

### Private panel cache on Windows

The dashboard compresses up to four static files at once. Preparing 69 files went from 226.5 to 169 ms (12 restart pairs). The single fresh installs showed no speedup. All 69 files matched their source after decoding.

## How to repeat

Build each revision with `cargo build --release --locked` and keep the two executables as `before.exe` and `after.exe`. The drivers need Python, and some need `psutil` or Node.

```powershell
python -B tools/benchmarks/rust_pair_benchmark.py forward.json before.exe after.exe
python -B tools/benchmarks/rust_pair_benchmark.py reverse.json after.exe before.exe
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

Run both launch orders and report the losses with the wins.

The [full older text](https://github.com/Opus67-User/FxServer-Rust/tree/b590a50f494b2740145ae578653d22d6e8b523dc/docs) has every table, method and raw sample link.
