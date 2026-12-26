![FxServer-Rust — a local FiveM server written in Rust](docs/images/header.png)

Run a **local FiveM Freeroam server** with OneSync, Mumble voice and Lua resources.
This experimental port targets GTA V Legacy build 3889. Public server listing and
full FXServer compatibility are still in development.

[Setup guide](docs/guide.md) · [MySQL](docs/local-mysql.md) · [Compatibility](docs/native-compatibility.md) · [Roadmap](TODO.md) · [FiveM client tests](testing.md)

## Set up a local FiveM server on Windows

1. [Download FXServer.exe](https://github.com/Pandatean/FxServer-Rust/releases/download/v0.1.0-beta.5/FXServer.exe) ([Beta 5](https://github.com/Pandatean/FxServer-Rust/releases/tag/v0.1.0-beta.5)) into a new writable folder on Windows 10 or 11 x64.
2. Double-click it, enter `n` for Local and set up [txAdmin](docs/txadmin.md) at http://127.0.0.1:40120. First launch needs internet.
3. Start the server in txAdmin. In FiveM press **F8** and enter `connect 127.0.0.1:30120`.

The current **dev build** uses [Windows Legacy 38790](https://cfx-downloads.akamaized.net/prod/01a260ac-f333-769c-9376-ad0c8e680179/server.7z) and [txAdmin 8.1.3](https://github.com/citizenfx/txAdmin/releases/tag/v8.1.3). The Beta 5 download above predates this update. [Build the new launcher](docs/guide.md#developer-commands) to use it. It downloads and unpacks the verified runtime without external `curl.exe`, `tar.exe` or 7-Zip.

Stop txAdmin and the game server, back up your installation and server data, then replace only the top-level `FXServer.exe`. The dev launcher saves recognized 38781 installations as `txRuntime.38781` and `escrowRuntime.38781` when each is first upgraded. It keeps `txData` and your server configuration in place. See [upgrade and recovery](docs/txadmin.md#portable-setup-progress-and-recovery) for custom runtime files.

On first launch, choose [Local or Online](docs/txadmin.md#network-setup) in the console. Enter `y` for Online or `n` for Local. Use the txAdmin wizard to create or select your server data. Online binds the game to `0.0.0.0`. Remote dashboard access and port forwarding require separate choices.

For standalone play run `.\FXServer.exe +exec server.cfg`. For [Asset Escrow](docs/asset-escrow.md#portable-release), put `sv_licenseKey` in the active private CFG. txAdmin starts the Rust server with Escrow automatically. [Build from source](docs/guide.md)

## npm packages

Server `.js` scripts can use npm packages through `require` and `import`. Run `npm install <package>` in the resource folder and restart the resource. Packages that use workers, child processes or native add-ons need [a permission line in `server.cfg`](docs/guide.md#nodejs-verification), as on FXServer.

## OneSync fog of war

The server checks each observer's camera separately. It can withhold updates for players and occupied vehicles behind solid map geometry while keeping players visible through clear glass. With OneSync enabled, add `set sv_enableFogOfWar true` to `server.cfg` and restart. If `fog-of-war.bin` is missing, the server starts **without filtering** and downloads it from the newest [release](https://github.com/Opus67-User/FxServer-Rust/releases) that includes the file. Restart once the download is verified. [Game props](docs/fog-of-war.md#game-props) such as containers and solid fences also hide players when `fog-of-war-props.bin` is installed, including where custom maps place them. Walls from [custom maps](docs/fog-of-war.md#resource-maps-and-interiors) in started resources are added automatically. For filtering from the first connection, install the map before startup. [Custom maps and troubleshooting](docs/fog-of-war.md).

On an i7-13700H, ticks with 64 moving players in one area fell from **16.4 to 7.5 ms**, or 5.9 ms after [sorting an existing map](docs/fog-of-war.md#build-a-custom-collision-file). All outgoing bytes matched. Startup takes about 70 ms longer. [Measurements](docs/fog-of-war.md#faster-sight-lines-and-shared-tick-data)

The following measurements predate camera reporting and occupied vehicle filtering. On Windows 11 with the full exterior map, the median server working set at readiness fell from **3,705 MiB to 35.6 MiB** with the same file and **24.7 MiB** with the packed file. Time to the first status response was 26.17 s, 1.24 s and 0.183 s respectively. The OS file cache was warm. With 64 simulated peers, the packed build used 31 MiB at the end of active movement and Lua reply p95 fell from 8.1 to 6.5 ms. Live payload traffic rose from 0.673 to 1.107 MB/s with more delivered updates. A first pass over 384 scattered sites took 39 → 180 ms. With the filter off, working set rose by 0.13 MiB.

With the filter off, eight-worker HTTP keep-alive measured 16,763 → 16,213 requests/s (p95 0.943 → 0.975 ms). Fresh TCP measured 5,298 → 3,735 requests/s in Python (p95 1.621 → 6.007 ms) and 34,698 → 34,010 in the Rust driver (p95 0.294 → 0.306 ms). Longer Python trials measured 4,687 → 4,767 requests/s (p95 1.819 → 1.873 ms). Lua batches of 500 iterations took 0.566 → 0.542 ms for named calls and 0.690 → 0.662 ms for hashed calls. All 13 workload checksums matched.

Build `b9d88c4e3` and `e109967fa` with `cargo build --release --locked --bin fxserver-rust`. Save them as `before.exe` and `update.exe`. Run the following with psutil installed, then repeat the HTTP benchmarks in reverse order with new output files. [Map, network and HTTP measurements](docs/fog-of-war.md#release-measurements)

```powershell
python -B tools/benchmarks/fog_of_war.py startup.json before.exe update.exe --raw raw/fog-of-war.bin --packed compact/fog-of-war.bin --dictionary server-data/onesync-dictionary.bin --rounds 3
python -B tools/benchmarks/rust_pair_benchmark.py pair.json before.exe update.exe
python -B tools/benchmarks/rust_pair_benchmark.py fresh.json before.exe update.exe --tcp-control
python -B tools/benchmarks/tcp_phases.py tcp8.json before.exe update.exe --workers 8 --rounds 12 --count 100
```

## Active OneSync players

The [Windows mixed load test](docs/benchmarks.md#windows-mixed-load-on-december-16) kept 32 simulated peers together for an hour, with 60 additional joins and departures and 3,456 verified downloads. Both runs received all 2,304,000 movement acknowledgements, 230,400 Lua replies and 115,200 forwarded events. A separate 120-second run with 1,000 simulated peers and network loss received 99.90% of movement ACKs and all ordered replies. It verified 9,000 files. These are loopback transport tests.

A Linux loopback test kept **1,000 simulated players** connected and moving for 60 seconds in groups of 16. The server acknowledged 1,200,000 movement updates and delivered all 120,000 Lua replies and 60,000 damage events. Script p95 was 11.9 ms. The server socket recorded zero drops in this run. Production capacity depends on scripts, player density and network conditions.

Run `FX_ONESYNC_DICTIONARY="$PWD/server-data/onesync-dictionary.bin" cargo test --release --locked --test server_administration active_onesync_load -- --ignored --nocapture` on Linux. [Workload and controls](docs/benchmarks.md#active-onesync-players)

[Mixed gameplay and download tests](docs/benchmarks.md#stream-downloads-during-gameplay) add authenticated clothing, vehicle and map downloads. With 1,000 simulated players and 32 download workers, movement ACKs rose from 93.36% to 99.68–100% on a shared host. File throughput fell by 5–9% in these runs. With [separate CPU budgets](docs/benchmarks.md#udp-isolation-during-download-bursts), both updated runs delivered all 600,000 movement ACKs, 60,000 Lua replies and 30,000 damage events with zero server socket drops. Each run verified 9,000 synthetic files.

In the [Windows repeat with shared CPUs](docs/benchmarks.md#windows-repeat-with-shared-cpus), the transfer difference changed direction with launch order at both 8 and 32 download workers. All four runs before UDP isolation failed the gameplay checks. All four runs after isolation and both runs of the current embedded game host passed. The [registry controls](docs/benchmarks.md#separating-registry-calls-from-lua-path-matching) show why comparisons need equal path lengths.

To repeat the 30-second burst, use the command above with `active_onesync_streaming` as the filter and set `LOAD_BURST=1 LOAD_WORKERS=32 LOAD_SECONDS=30`. For [simulated player links](docs/benchmarks.md#simulated-network-conditions) with jitter, packet loss and download limits, add `LOAD_WAN=1` and use `LOAD_SECONDS=60`. The updated run with separate CPU budgets recorded 99.90% movement ACKs and zero server socket drops.

## Windows TCP and Lua resource memory

With 128 Lua resources, the server's unique resident memory fell from **61.92 to 60.48 MiB** in 24 paired starts. Every pair used less memory. Median readiness took 497 → 506 ms. With 80 Lua resources and five Node workers, combined unique memory fell from 122.27 to 121.22 MiB. A separate 64-connection test used 7.68 → 5.21 MiB after reusing sockets that had received 60,000-byte header values. Small headers used 2.82 → 2.81 MiB.

| Fresh TCP workers, Rust driver | Requests/s | Total p95 |
| ---: | ---: | ---: |
| 1 | 3,250 → 3,295 | 303 → 298 µs |
| 8 | 15,028 → 15,009 | 659 → 656 µs |
| 32 | 14,290 → 14,469 | 3.279 → 3.329 ms |

The [earlier single-worker drop](docs/benchmarks.md#loopback-http-controls) varied even between identical executables. The timed Windows Python client sometimes spent 15 ms connecting before sending HTTP. With the new bounded connect, connect p95 against the same updated executable fell from 14.94 to 0.22 ms. The Python pair suite still measured 4.6% lower throughput on fresh single-worker connections. Established eight-worker HTTP measured 6,510 → 6,520 requests/s with p95 of 2.380 → 2.363 ms.

In 5,000-iteration Lua batches, general hash dispatch took 16.382 → 14.279 ms. Named and specialized hash calls took 7.502 → 7.522 and 8.870 → 8.875 ms. All 13 standard and six extended checksums matched. These are local release tests without connected players or txAdmin.

Build `10dbe421` and `a7167147` with `cargo build --release --locked --bin fxserver-rust`. Save them as `before.exe` and `update.exe`. Run the following with psutil installed, then reverse the executables and use new output names. [All trials, controls and commands](docs/windows-tcp-memory.md) · [Earlier Lua memory results](docs/benchmarks.md#lua-resource-memory-on-windows)

```powershell
python -B tools/benchmarks/resource_startup.py memory.json before.exe update.exe --cases lua128 --rounds 12 --process-memory
python -B tools/benchmarks/http_stability.py connection.json before.exe update.exe --connection-memory
python -B tools/benchmarks/tcp_phases.py tcp.json before.exe update.exe --workers 1 --rounds 16 --count 192
python -B tools/benchmarks/rust_pair_benchmark.py pair.json before.exe update.exe
```

## Large streaming resources

The server now prepares [large packs](docs/guide.md#large-streaming-resources) with up to 16 workers. For a 26,296-file clothing pack, median startup fell from 5.85 to 4.22 s with a new cache and from 0.39 to 0.28 s with a reused cache. The control needed higher limits to load the pack. All 26,296 downloads matched their source files. One of three new-cache runs took 13.09 s.

On the same Windows machine, eight-worker HTTP keep-alive throughput was 18,069 → 18,120 requests/s (p95 0.771 → 0.793 ms). Fresh TCP fell from 5,946 to 4,164 requests/s in Python (p95 1.274 → 1.395 ms). The native driver timed out at full load and measured 35,499 → 36,099 requests/s at reduced load (p95 277 → 278 µs). Median Lua batches of 500 iterations took 0.602 → 0.556 ms for named calls and 0.689 → 0.665 ms for hashes. All 13 checksums matched.

Build both versions with `cargo build --release --locked --bin fxserver-rust`. Run `stream_pack_benchmark.py` with three trials and `rust_pair_benchmark.py` with the two release executables. [Controls, commands and measurement limits](docs/benchmarks.md#large-streaming-resources)

## Preview 15 vs FXServer 38781

Windows 11 x64 · i7-13700H · [Preview 15 release notes](https://github.com/Pandatean/FxServer-Rust/releases/tag/v0.1.0-preview.15)

| Local benchmark | Stock | Rust |
| --- | ---: | ---: |
| Startup with 128 Lua resources | 1.150 s | 0.518 s |
| HTTP keep-alive, 8 workers | 8,784 req/s | 12,761 req/s |
| Fresh TCP, 8 native workers | 26,992 req/s | 40,421 req/s |

Stock authenticated its license during startup and closed some keep-alive connections. Rust ran without Escrow. Rust finished **17 of 18 Lua workloads** faster in both launch orders. All checksums matched.

![Lua batch times fell by 69.8% for KVP reads, 53.6% for GetConvarInt and 24.8% for the resource registry.](docs/images/benchmarks.svg)

[Results and reproduction steps](docs/benchmarks.md#fxserver-38781-vs-fxserver-rust) · [Raw measurements](docs/observations/2026-12-14/preview15.json)

## Resource startup and runtime performance

### December 18 resource startup and downloads

In [Linux release tests](docs/performance-update.md#final-release-comparison) from `6be4b0f` to `8df2544`, a catalog of 512 simple script lists with one started resource reached `/info.json` in **78.2 → 29.0 ms**. Dynamic Lua manifests took 80.1 → 86.8 ms. Selecting 128 names from 512 packages took **404 → 202 µs**. Ten names took 107 → 137 µs. The server builds a temporary set only for at least 48 names and 256 packages. A batch of 1,000 KVP overwrites, reads and reopened prefix searches took **20.13 → 2.35 ms**. Rotating through 128 keys took 20.50 → 2.45 ms with a new search and 1.500 → 1.543 ms without one.

All 13 standard Lua checksums matched. At 5,000 iterations, named and hashed native batches took 6.304 → 6.553 ms and 7.243 → 7.610 ms. Eight established HTTP connections delivered 6,223 → 6,172 requests/s with p95 of 3.199 → 3.175 ms. At 32 established connections throughput fell from 5,684 to 5,261 requests/s and p95 rose from 12.258 to 13.739 ms. Results varied across runs on this shared host. The [private txAdmin 8.1.3 trials](docs/performance-update.md#private-txadmin-startup) showed only a 4.5 ms median paired improvement with 512 manifests on a prepared runtime.

See the [full measurements and reproduction steps](docs/performance-update.md#reproduction) and [earlier OneSync and txAdmin experiments](docs/performance-review.md). Build both revisions with `cargo build --release --locked --bin fxserver-rust` and save the executables under distinct names. Set `before` and `after` to those paths. Run with the latest benchmark scripts and repeat in reverse order using new output filenames.

```sh
python3 -B tools/benchmarks/resource_catalog.py catalog.json "$before" "$after" --rounds 12 --filter-counts 2 10 47 48 128 512
python3 -B tools/benchmarks/http_stability.py kvp.json "$before" "$after" --lua-control --native-iterations 5000 --lua-cases named hashed freshwrites rescan writes rotatescan rotatewrites kvpmutation kvpscan
python3 -B tools/benchmarks/rust_pair_benchmark.py controls.json "$before" "$after"
python3 -B tools/benchmarks/http_stability.py established.json "$before" "$after" --established
```

### Preparing txAdmin during installation

The launcher now prepares txAdmin resources and the game executable while Node.js can still be downloading. On Linux, with the verified 38790 archive cached and Node writes paced at 8 MiB/s, setup took **12.33 → 12.02 s**. The median saving across six pairs was **292 ms**. Without pacing, much of the difference came from variable extraction time. These [offline trials](docs/benchmarks.md#preparing-txadmin-during-installation) exclude downloads and panel startup.

The Linux game binaries were identical. In the repeated controls all 13 Lua checksums matched. Named and hashed native batches took 0.656 → 0.644 ms and 0.763 → 0.740 ms. Eight keep-alive workers delivered 8,186 → 7,729 requests/s with p95 latency of 2.307 → 2.288 ms. These differences show run-to-run variation.

Set `CFX_RUNTIME_ARCHIVE` to the [pinned 38790 archive](docs/txadmin.md#portable-setup-progress-and-recovery), `FX_SETUP_NODE` to the Windows Node 26.14.0 executable and `FX_SETUP_GAME` to a release server binary. Run `cargo test --release --locked --bin portable-setup compare_dashboard_preparation -- --ignored --nocapture --test-threads=1`. See the [Windows setup checks](docs/txadmin.md#windows-setup-checks) for the upgrade and rollback cases.

The Windows loader also distributes file verification by size while retaining the original digest order and read locks. On Linux, checking the same 100 Windows 38790 component files took **100.12 → 78.29 ms** with four workers. The txAdmin monitor took 10.06 → 8.34 ms. The [file verification test](docs/benchmarks.md#verifying-windows-runtime-files) checks the pinned SHA-256 on every run. Set `FX_HASH_ARTIFACT` to the extracted archive and run `cargo test --release --locked --test component_hash -- --ignored --nocapture --test-threads=1`.

### Earlier Linux experiments

The [Linux release experiments](docs/benchmarks.md#linux-release-experiments) include reproduction commands for 256-peer vehicle replay, admission and HTTP throttling. The queue index reduced median enqueue time for 1,024 requests from 6.34 to 1.12 ms. In six pairs after compilation, median time for the full 1,000-peer test was 882 ms with the scan and 905 ms with the index. Ordered HTTP eviction sped up saturated inserts and slowed ordinary updates. Both production paths retain the scan.

### Packaged Windows startup

On Windows 11 with a Ryzen 5 5500, preparing the private txAdmin 8.1.3 panel's 69 static files took **226.5 → 169 ms** with up to four concurrent gzip operations. Over 12 alternating restart pairs the median time to the first successful panel response fell from **1,109.5 to 1,070.5 ms** and game readiness from 1,266 to 1,219 ms. The panel was faster in 11 pairs. The single fresh panel run was slower at 16.91 → 18.11 s including setup. All 69 responses matched byte for byte with and without gzip.

The startup loader now reads a 950 KiB CFG once when nine relative paths resolve to it, preserving the nine executions. The old loader exhausted its 8 MiB budget on the ninth name. In standalone controls, 500 named and hashed Lua calls took 0.821 → 0.778 ms and 0.944 → 0.889 ms respectively. All 13 checksums matched. Eight keep-alive workers served 7,391 → 7,434 requests/s with p95 latency of 2.007 → 2.050 ms. Fresh TCP throughput at eight workers fell from 4,309 to 4,237 requests/s.

See [Windows measurements and reproduction steps](docs/benchmarks.md#private-panel-cache-on-windows). Use two 38790 packages and the same host for both. The restart driver downloads the runtime and dependencies once for each installation.

```powershell
python -B tools/benchmarks/portable_install.py restarts.json .\update\FXServer.exe --restart-baseline .\before\FXServer.exe --rounds 12
```

#### Earlier Windows builds and upgrades

On Windows 11 with a Ryzen 5 5500, the 38790 package with txAdmin 8.1.3 reached the first game `/info.json` response in **12.48 s on a fresh install, 2.42 s on restart and 9.80 s on upgrade** from 38781. The panel responded in 11.92, 2.28 and 9.31 s respectively. These are medians of three local launches per case with a prepared profile and automatic game startup. The 38781 package took 14.08 s fresh and 2.48 s on restart. The 38790 setup phase alone took 0.31 s longer on a fresh install.

With real downloads, two versus three workers took 22.15 versus 21.90 s for setup at an 8 MiB/s target and 5.36 versus 5.76 s uncapped. The default stays at three. In standalone controls, 500 named and hashed Lua iterations took 0.797 → 0.789 and 0.952 → 0.918 ms. All 13 checksums matched. Eight persistent HTTP connections delivered 7,119 → 7,111 requests/s with p95 latency of 2.109 → 2.118 ms.

Use [packaged builds and a disposable profile](docs/benchmarks.md#windows-portable-startup-on-december-17) with Python 3.12, `psutil` and `bcrypt`. The two commands download the actual runtime, Node.js and the OneSync dictionary several times.

```powershell
python -B tools/benchmarks/portable_install.py direct.json .\current\FXServer.exe --previous .\previous\FXServer.exe --rounds 3
python -B tools/benchmarks/portable_install.py workers.json .\current\FXServer.exe --compare-workers 8 --rounds 3
```

### Private txAdmin startup

With a fresh profile on Linux and Node 22.24.0, median time from launching txAdmin to the Rust game's first successful `/info.json` response fell from **926 ms on 38781 with 8.1.2 to 849 ms on 38790 with 8.1.3**. The panel itself took 728 → 735 ms. Waiting for the staggered IP checks in 8.1.3 took the game to 2,450 ms. The private launcher skips that lookup. A separate test with the 38790 archive already downloaded reduced setup from 2,579 to 2,455 ms. Neither test timed a Windows installation or a FiveM join.

Standalone controls showed mixed results. Named and hashed Lua batches took 0.690 → 0.628 ms and 0.759 → 0.767 ms. Eight persistent HTTP connections delivered 8,579 → 8,377 requests/s with p95 latency of 1.944 → 2.158 ms. All 13 Lua checksums matched.

[Measurements, inputs and commands](docs/benchmarks.md#private-txadmin-startup-on-december-17) · [Windows setup](docs/txadmin.md#portable-setup-progress-and-recovery)

```sh
CFX_RUNTIME_ARCHIVE="$archive" cargo test --release --locked --bin portable-setup installs_verified_dashboard_from_real_archive -- --ignored --nocapture
python3 -B tools/benchmarks/txadmin_startup.py "$work/txRuntime" target/release/fxserver-rust "$work/onesync-dictionary.bin" --node "$node22"
python3 -B tools/benchmarks/rust_pair_benchmark.py forward.json "$before" "$after"
python3 -B tools/benchmarks/rust_pair_benchmark.py reverse.json "$after" "$before"
```

### December roadmap comparison

On Windows with an i7-13700H, the median for one persistent HTTP connection rose from **4,581 to 4,902 requests/s** and p95 fell from **0.298 to 0.281 ms**. At eight persistent connections p95 rose from 2.355 to 2.414 ms. The two launch orders varied substantially. Lua batches of 500 iterations using named natives took **0.689 → 1.107 ms** and the hashed equivalent took **0.873 → 1.279 ms**. All 13 Lua checksums matched. A second Lua comparison pinned to one logical processor measured 0.810 → 0.756 ms and 0.954 → 0.892 ms respectively. The reversal makes a general speedup or slowdown uncertain.

Build each revision with `cargo build --release --locked` in a separate target directory. Save the executables from `cf5cccb95` and `bdd48ec32` as `before.exe` and `after.exe` respectively. Run both orders on the same host.

```powershell
python -B tools/benchmarks/rust_pair_benchmark.py forward.json before.exe after.exe
python -B tools/benchmarks/rust_pair_benchmark.py reverse.json after.exe before.exe
```

[All HTTP and Lua results, controls and focused experiments](docs/windows-roadmap-checks.md#combined-release-comparison)

### Windows memory including Node

Across five warm ESX pairs (74 resources, three Node workers), the median sum of working sets fell from **269.46 to 251.14 MiB** and unique resident memory from **162.26 to 143.92 MiB**. With Qbox (81 resources, six Node workers), three launches per build measured **426.07 → 422.85 MiB** and **226.98 → 218.57 MiB** respectively. Both tests excluded txAdmin, MariaDB and connected players. The large clothing profile benefited most. Stream transfers were slower in several trials, and CPU results varied by run.

To reproduce, build `8ae595e` and `0b02ec1` with `cargo build --locked --release --bin fxserver-rust`. Follow the [profile setup, timing and download checks](docs/benchmarks.md#windows-memory-with-client-assets). Run `python -B tools/benchmarks/rust_pair_benchmark.py ab.json before.exe update.exe` and repeat with the executables reversed and a separate output file. See the [five-minute load measurements and Windows commands](docs/benchmarks.md#reproduce-the-mixed-load).

In the [repeat controls](docs/benchmarks.md#december-16-lua-and-http-controls), 500 named and hashed Lua calls took 0.581 → 0.553 ms and 0.657 → 0.638 ms respectively. All 13 checksums matched. Eight keep-alive workers reported 16,598 → 16,032 requests/s with p95 of 0.957 → 0.893 ms. At one worker throughput fell from 14,616 to 9,657 requests/s.

### Lua, Node and RPF startup

On Windows 11, registering Lua natives and helpers in 128 resource VMs took **392.9 → 340.7 ms** (13.3% less). Time to the first local `/info.json` response fell from 749.1 to 694.5 ms, including a slower script phase (141.8 → 150.9 ms). A batch of 100 Lua resource restarts took 380.9 → 333.6 ms. Packing 4 MiB across 1,024 small client files took **315.1 → 186.5 ms** (40.8% less), with a 0.85 MiB increase in peak working set. All archive checksums matched. The 32-file layout changed little.

With one JavaScript resource and the Windows Node capability cache populated, readiness improved from **627.4 to 436.6 ms on Node 22** and **637.3 to 455.9 ms on Node 26**. First starts still ran the probe and showed no consistent gain (649.6 → 641.5 ms and 658.1 → 675.7 ms respectively). These alternating release trials used generated resources on loopback without players, txAdmin or a database.

The named and hashed Lua batches took 0.858 → 0.788 ms and 0.960 → 0.930 ms. All 13 checksums matched. At eight keep-alive workers, HTTP throughput changed from 6,035 to 6,137 requests/s and p95 from 2.412 to 2.496 ms. Single-worker keep-alive throughput fell 10.0% in the main control and 1.1% on an empty server with an established connection.

[Full results and limits](docs/benchmarks.md#lua-registration-node-startup-and-rpf-packaging) · [Raw samples](docs/observations/2026-12-15/resource-startup-dee379d.json)

Build `e21005a` and `dee379d` with `cargo build --release --locked --bin fxserver-rust`. Save the executables in `$out` as `before.exe` and `after.exe`. Run the following in PowerShell from the updated checkout with Python assertions enabled. Set `$node22` and `$node26` to absolute Node 22.23.3 and 26.15.0 executable paths.

```powershell
$before = "$out/before.exe"
$after = "$out/after.exe"
python -B tools/benchmarks/resource_startup.py "$out/startup.json" $before $after --node $node22 --rounds 9
python -B tools/benchmarks/resource_startup.py "$out/node26.json" $after $before --node $node26 --rounds 7 --cases node1_first node1 node8
python -B tools/benchmarks/runtime_paths.py "$out/runtime.json" $before $after --cases profile128 restart --rounds 7
python -B tools/benchmarks/rust_pair_benchmark.py "$out/controls.json" $before $after
python -B tools/benchmarks/rust_pair_benchmark.py "$out/reversed.json" $after $before
python -B tools/benchmarks/http_stability.py "$out/established.json" $before $after --established
python -B tools/benchmarks/http_stability.py "$out/established-reverse.json" $after $before --established
```

### ESX with a large clothing pack

With the same Windows ESX profile and three Node workers, releasing the startup paths and mapping large standalone streams reduced **283.75 → 267.79 MiB** of summed working sets. Unique resident memory fell from 176.66 to 160.72 MiB. The ten clothing packs alone used 103.18 → 91.87 MiB after six download passes. An empty OneSync server stayed near 14.5 MiB. These loopback tests exclude players, txAdmin and MariaDB.

Median readiness changed from 1,201 to 1,219 ms. The local status route handled 15,211 → 16,779 requests/s at p95 0.125 → 0.106 ms. The independent eight-worker HTTP control measured 12,982 → 15,692 requests/s at p95 1.196 → 1.040 ms. Named and hashed Lua batches took 0.530 → 0.579 ms and 0.672 → 0.662 ms. All 13 checksums matched. Sampled stream batches took 16.407 → 19.997 ms in separate launches and 16.676 → 15.848 ms when alternating requests across running servers. Large standalone files trade temporary disk space for lower private memory.

To reproduce, build 86936e0 and the updated version with `cargo build --release --locked`. Save both binaries in `$out` as `before.exe` and `after.exe`. Follow the [ESX and transfer procedure](docs/benchmarks.md#stream-paths-and-standalone-files) and run `python -B tools/benchmarks/rust_pair_benchmark.py "$out/pair.json" "$out/before.exe" "$out/after.exe"`.

#### Earlier archive mapping results

On a Windows ESX profile with 74 advertised resources and 50,335 clothing stream entries, the server and three Node workers used **362.96 → 284.41 MiB** of summed working sets four seconds after readiness. Private resident memory fell from 255.89 to 177.40 MiB. Warm startup took 1,298 → 1,197 ms. The local status endpoint handled 14,345 → 15,427 requests/s at p95 0.184 → 0.116 ms. Ten clothing archive downloads took 25.509 → 25.266 ms. The OS may keep mapped pages resident after downloads. These idle, loopback results exclude txAdmin, MariaDB and connected players.

For reproduction, build bb58644 and 86936e0 with `cargo build --release --locked` and save them as `before.exe` and `after.exe` in `$out`. Follow the [ESX profile and download procedure](docs/benchmarks.md#large-clothing-resources-on-windows) with the same assets and warm cache. Run the independent controls with `python -B tools/benchmarks/rust_pair_benchmark.py "$out/pair.json" "$out/before.exe" "$out/after.exe"`. Named and hashed Lua batches took 0.535 → 0.533 ms and 0.677 → 0.674 ms. All Lua checksums matched. Single-client fresh TCP throughput fell from 185 to 176 requests/s and KVP mutation rose from 8.400 to 8.678 ms. Timings varied across runs.

### Script memory after startup

Five alternating Windows release pairs with 80 Lua resources and five Node workers reduced the **sum of working sets from 334.89 to 250.19 MiB** and unique resident memory from 190.21 to 127.85 MiB. The sample was taken two seconds after readiness without players or txAdmin. A separate three-pair test with loadscreen and screencapture reduced the working-set sum from 132.93 to 117.91 MiB. See [measurements and limitations](docs/benchmarks.md#script-memory-after-startup).

The separate eight-client keep-alive test measured 14,575 → 16,378 requests/s and p95 0.878 → 0.873 ms. Single-client fresh connections fell from 182 to 138 requests/s. Named and hashed Lua batches rose from 0.546 to 0.577 ms and 0.647 to 0.666 ms. All Lua checksums matched. The controls varied between runs.

Build 8c7e9ec and the revision introducing the memory benchmark with `cargo build --release --locked`. Save the binaries as `before.exe` and `after.exe` in `$out`. With Node 26.14.0 on PATH and Python psutil installed, run from the updated checkout.

```powershell
python -B tools/benchmarks/node_memory.py "$out/before.exe" "$out/after.exe" --rounds 5
python -B tools/benchmarks/rust_pair_benchmark.py "$out/pair.json" "$out/before.exe" "$out/after.exe"
```

### ESX Legacy 1.16.4

On Windows, comparing `c897117` with `6d467a9`, five unprofiled pairs reduced median first ESX initialization from **2442 to 2356 ms** and restart from **2304 to 2256 ms**. First-start Rust CPU through ESX initialization fell from 2146 to 2066 million cycles. Peak Rust working set fell from 44.68 to 41.61 MiB and the separate Node peak from 66.50 to 59.63 MiB. The tests started fresh schemas and repeated each launch with persisted state. They did not time txAdmin installation or a real player joining.

The longer HTTP repeat lost 2% throughput on first launches (5170 → 5066 requests/s, p95 0.231 → 0.239 ms). Named and hashed Lua batches took 15.504 → 15.653 ms and 18.726 → 18.393 ms respectively. Some Lua and TCP cases regressed. See [measurements, controls and setup](docs/esx-startup.md).

Build both commits with `cargo build --release --locked` and save them in an external directory as `before.exe` and `compact.exe`. Set `$out` to that directory. Use the [isolated ESX profile](docs/esx-startup.md#reproduction) for each first launch and restart. Run the independent controls from the candidate checkout.

```powershell
python -B tools/benchmarks/rust_pair_benchmark.py "$out/normal.json" "$out/before.exe" "$out/compact.exe"
python -B tools/benchmarks/rust_pair_benchmark.py "$out/reverse.json" "$out/compact.exe" "$out/before.exe"
python -B tools/benchmarks/http_stability.py "$out/longlua.json" "$out/compact.exe" "$out/before.exe" --lua-control --native-iterations 10000 --lua-cases arithmetic simulation named hashed hash convar state registry kvp kvpmutation kvpscan
```

### Earlier resource and transport benchmarks

On Windows, comparing main `2710455` with dev `500383d`, median time to the first status response fell from **347.87 to 292.53 ms** with 512 simple resources discovered and one started. Starting 128 Lua VMs took 560.55 → 533.10 ms. With 4,096 stream entries, configuration p95 fell from 0.640 to 0.449 ms. Eight concurrent downloads of the same file on established connections reduced process reads from 128 to 85 MiB and elapsed time from 122.60 to 113.11 ms. The Node timer test on `93b71f8` took 1,219.95 → 195.69 ms for 500 active ticks with 10,000 sleeping timers.

Eight keep-alive workers delivered 6,831 → 6,924 requests/s with p95 of 2.247 → 2.241 ms. Batches of 10,000 named and hashed Lua calls took 15.697 → 14.930 ms and 18.166 → 18.203 ms respectively. All 13 paired Lua checksums matched.

Results varied by workload. Fully dynamic discovery was 16.4% slower in five pairs and 2.0% slower in a 16-pair repeat. At 32 keep-alive workers throughput fell 1.9%. One worker opening fresh connections lost 15.0% throughput. With new connections four distinct downloads took 6.3% longer and eight identical ones took 3.9% longer. Dev includes two concurrent commits. See [all comparisons, raw samples and limitations](docs/runtime-paths.md).

Build both revisions with `cargo build --release --locked` and copy the executables to `before.exe` and `after.exe` in a separate directory. From the candidate checkout run the following commands with the paths adjusted to that directory.

```powershell
python -B tools/benchmarks/startup_scaling.py start.json before.exe after.exe --suite startup --rounds 5
python -B tools/benchmarks/rust_pair_benchmark.py pair.json before.exe after.exe
python -B tools/benchmarks/http_stability.py lua.json after.exe before.exe --lua-control --lua-cases state registry kvp kvpmutation kvpscan named hashed simulation --native-iterations 10000
python -B tools/benchmarks/runtime_paths.py paths.json before.exe after.exe --rounds 5 --cases pack largeconfig dynamic512 --batches 5
python -B tools/benchmarks/runtime_paths.py warmpack.json after.exe before.exe --cases warmpack --rounds 40
python -B tools/benchmarks/runtime_paths.py repeat.json after.exe before.exe --cases dynamic512 --rounds 16
```

## Earlier Rust builds compared

The [Windows packaging change](docs/benchmarks.md#windows-single-file-size) reduced the single EXE from **34.33 MB to 23.11 MB** (−32.7%) against `b5242120c`. Build both with `cargo xtask package` using the same bridge. Copy each package's `package/escrow-host.exe` to `before.exe` and `after.exe` respectively, then run `python -B tools/benchmarks/rust_pair_benchmark.py pair.json before.exe after.exe`.

In one launch order, eight-worker keep-alive throughput rose from 17,140 to 18,393 requests/s (p95 0.837 → 0.794 ms). Fresh TCP rose from 8,390 to 8,739 requests/s with worse p95 (1.235 → 1.300 ms). Named Lua batches took 0.569 → 0.558 ms and hashed batches 0.680 → 0.711 ms. All 13 checksums matched. These medians cover seven HTTP trials and nine Lua samples per workload. They exclude installation and do not establish a speedup.

In a synthetic 96-player test across eight routing buckets, OneSync frame time fell **67%** (1.014 → 0.333 ms). Both builds matched all 20 live State Bags checks with two FiveM clients. Warm startup with 512 manifests and 128 Lua VMs was nearly unchanged at 404 → 406 ms.

With eight native HTTP workers opening fresh TCP connections on Windows loopback, the server handled **36,736 → 39,635 requests/s (+7.9%)**. Response p95 fell from 280 to 259 µs. The original Python test measured 8,278 → 8,010 requests/s (−3.2%), with 36 wins per build. For 500 Lua iterations, named calls took 0.556 → 0.555 ms and hashed calls took 0.660 → 0.665 ms.

Build both revisions with `cargo build --release --locked --bin fxserver-rust`. Run `python -B tools/benchmarks/tcp_phases.py tcp.json before.exe after.exe` in both launch orders. [TCP measurements](docs/benchmarks.md#fresh-tcp-connections) · [P2 results](docs/benchmarks.md#network-and-game-ticks)

[Earlier HTTP and download trials](docs/http-stability.md)
