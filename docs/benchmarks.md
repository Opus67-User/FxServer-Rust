# Benchmarks

The [OneSync fog of war comparison](fog-of-war.md#release-measurements) covers collision memory, server startup, visibility queries and moving peers behind concrete and glass.

The [Windows TCP and memory comparison](windows-tcp-memory.md) separates connection setup from HTTP response time. It covers three memory tests with 128 Lua resources, a mix of Lua and Node resources, and 64 keep-alive connections.

See [resource startup and runtime paths](runtime-paths.md) for the December 15 release comparisons, workload checks and reproduction commands.

## Preparing txAdmin during installation

The [installer](../src/portable/setup.rs) now prepares the dashboard and Rust game host in the verified staging directory while the dictionary and Node.js jobs can still be active. A new runtime becomes visible only after all three jobs succeed. An upgrade also rechecks the old host before moving it to the backup. The order on an existing, current installation is unchanged.

The [release probe](../src/portable/dashboard_probe.rs) compared the old order and the staged order inside one process on the [December 18 Linux host](performance-update.md). Each sample started with a new directory and a cached, verified Windows 38790 archive. The test read the pinned 99,791,176-byte Node 26.14.0 executable from memory, wrote it in 256 KiB chunks and ran the installer's hash and publication checks. One profile paced those writes at 8 MiB/s. The other had no delay. The game input was the Linux release executable from `8df2544`, compressed before timing with the package builder's zlib settings. Installation included its decompression, verification and file write.

Each profile used one warm-up pair and six measured pairs in alternating order. [All 28 trials](observations/2026-12-18/dashboard-preparation.json) verified the installed Node and game bytes and checked the dashboard assets again after timing. Pair zero is the warm-up. The timer covered archive verification and extraction through the completion of setup. It excluded copying the archive into the cache, network transfers, dictionary setup, panel launch and client connections.

| Node file writes | Median setup before → after | Median paired saving | Earlier completion |
| --- | ---: | ---: | ---: |
| Paced at 8 MiB/s | 12,325.6 → 12,021.9 ms | 291.9 ms | 6/6 |
| Unpaced | 3,333.6 → 2,944.5 ms | 348.3 ms | 6/6 |

With paced writes, the median time remaining after Node was ready fell from 294.7 to 1.7 ms. The dashboard and game files finished first in all six staged trials. Without pacing, Node finished before archive extraction in both versions. Extraction alone took 3,107.4 → 2,779.0 ms with the same code. That variation explains much of the unpaced result. Neither set establishes a Windows download or first-join improvement.

The [game controls](observations/2026-12-18/dashboard-controls.json) used byte-identical Linux release binaries saved before and after the launcher change. The two launch orders gave 18 Lua batches and 14 HTTP rounds per copy and workload. All 13 Lua checksums matched. Named and hashed native calls took 0.656 → 0.644 ms and 0.763 → 0.740 ms per 500 iterations. KVP mutation took 6.97 → 8.29 ms. At eight workers, keep-alive throughput fell from 8,186 to 7,729 requests/s with p95 of 2.307 → 2.288 ms. Fresh connections delivered 3,789 → 3,784 requests/s with p95 of 4.529 → 4.357 ms. A single worker opening new connections had a higher p95 of 0.383 → 0.513 ms. These changes illustrate the variation on a shared host.

For the offline comparison, set `CFX_RUNTIME_ARCHIVE` to the [pinned archive](txadmin.md#portable-setup-progress-and-recovery) and `FX_SETUP_NODE` to the [pinned Node binary](https://nodejs.org/dist/v26.14.0/win-x64/node.exe). Use a release host as `FX_SETUP_GAME`. The probe treats these files as data. It refuses to download missing inputs.

```sh
cargo build --locked --release --bin fxserver-rust
export FX_SETUP_GAME="$PWD/target/release/fxserver-rust"
export CFX_RUNTIME_ARCHIVE FX_SETUP_NODE
cargo test --locked --release --bin portable-setup compare_dashboard_preparation -- --ignored --nocapture --test-threads=1
work=$(mktemp -d)
cp "$FX_SETUP_GAME" "$work/final"
cp "$FX_SETUP_GAME" "$work/staged"
python3 -B tools/benchmarks/rust_pair_benchmark.py "$work/forward.json" "$work/final" "$work/staged"
python3 -B tools/benchmarks/rust_pair_benchmark.py "$work/reverse.json" "$work/staged" "$work/final"
```

The [Windows package test](../tools/benchmarks/portable_startup.ps1) checks the fresh runtime at the first directory observation during polling and after HTTP readiness. It checks a `txData` marker through restart and upgrade, verifies the old host in `txRuntime.38781` when the host changes and exercises UDP discovery with each installed game executable. Use the [Windows comparison](#reproduce-the-windows-runs) for complete download and game timings.

### Verifying Windows runtime files

The [verification workers](../src/components/windows/hashing.rs) read lengths from the already open files and assign each file, largest first, to the worker with the fewest bytes assigned so far. The [Windows host](../src/components/windows.rs) retains its original list of read locks. Each worker writes the SHA-256 into the file's original slot. The combined hash still covers the original name order and every byte. The worker count stays capped at four.

The [release test](../tests/component_hash.rs) used the same worker code for both schedules with four threads and a 64 KiB read buffer per thread. The control divided the list into contiguous groups. The [two runs](observations/2026-12-18/component-schedules.json) on Linux each alternated the schedules for 16 measured pairs after one warm-up pair per group. Timings include opening files, fetching file lengths for the new schedule and combining digests. Both schedules matched all three pinned 38790 digests on every trial. The file groups can be checked in different processes. Their times should not be added to estimate panel startup.

| File group | Files | Median by name → by size | Faster pairs |
| --- | ---: | ---: | ---: |
| Components and DLLs | 100 | 100.12 → 78.29 ms | 29/32 |
| txAdmin monitor | 155 | 10.06 → 8.34 ms | 29/32 |
| Mono | 195 | 27.33 → 9.41 ms | 32/32 |

These are warm-file measurements on the Linux host above. The Windows application holds read locks until the runtime is released. The Windows test checks blocked writes, a preexisting writer, a missing input and a same-size modification. The portable test checks empty files, tied lengths, files larger than one read and one to four workers. The Linux game executable and the [Lua and HTTP controls](observations/2026-12-18/dashboard-controls.json) are unchanged.

Set `FX_HASH_ARTIFACT` to the directory containing the extracted original 38790 `components.json`, DLLs and `citizen` tree.

```sh
export FX_HASH_ARTIFACT
for pass in 1 2
do
    cargo test --release --locked --test component_hash -- --ignored --nocapture --test-threads=1
done
```

## December 18 performance review

The [release comparison](performance-update.md#final-release-comparison) covers simple manifest lists, KVP searches across checkpoints and large package filters. See the [final samples](observations/2026-12-18/final-controls.json) and [reproduction commands](performance-update.md#reproduction). The initial comparison includes [txAdmin launches and filtered requests](observations/2026-12-18/release-catalog.json) and [Lua and HTTP controls](observations/2026-12-18/release-controls.json).

The [five original investigations](performance-review.md) also cover event dispatch, OneSync and Windows installation. Apply the [experimental patch](observations/2026-12-18/candidates.patch) only to the [pinned review tree](performance-review.md#reproduction). The review also lists [costs still under investigation](performance-review.md#costs-still-under-investigation).

## Lua resource memory on Windows

The [measurements](observations/2026-12-17/windows-lua-memory.json) compare `18659eda` and `c67ef736` on Windows 11 Pro 10.0.26300, Ryzen 5 5500, Rust 1.100.1, Python 3.12.14, psutil 7.2.2 and Node 26.15.0. Both are release builds of the game server. The tests use temporary local fixtures without txAdmin, connected players or a production database.

The affected entity, blip and RPC handlers convert primitive arguments in Rust. Each resource VM retains one Lua function for the remaining argument types. Each call supplies its native hash, including when a metamethod calls another native. Lua wrappers that require a bound converter still receive one. The converter stays in its owning VM.

An intermediate build reduced memory but took 5.481 ms for 100,000 iterations of the Lua math workload against 4.546 ms for the baseline with fixed CPU affinity. A run with two copies of each build reproduced the slowdown in shorter batches. The final VM uses a smaller operation record for its existing numeric loop batches. It combines a remainder and a square only when the square consumes and overwrites that same register. It preserves the original count-hook positions. The numeric floor path truncates representable values and corrects negative fractions. The [vendored Lua notes](../vendor/lua-src/README.md) describe the guards.

In the next intermediate build, 50,000 calls to `GetConvarInt` took 14.362 ms, up from 13.818 ms with fixed affinity. The final integer parser reads the digits once, accumulating a nonpositive value with checked arithmetic to represent `i32::MIN` exactly. It shares the whitespace, sign and leading digit checks with the prefix parser. No configuration values are cached.

To isolate the Lua heap, a separate run loaded 16 server-only resources named `probe000` through `probe015`. Each declared one script with the following body. After startup, the driver ran each resource name once as a console command. All 16 readings were 401,285 bytes before and 366,906 bytes after, a saving of **33.6 KiB per VM** (8.6%). This measures Lua allocations after collection. The process measurements below also include other allocations and the executable.

```lua
local name = GetCurrentResourceName()
RegisterCommand(name, function()
    collectgarbage("collect")
    print("HEAP_" .. name .. "=" .. math.floor(collectgarbage("count") * 1024))
end, false)
```

The startup driver discarded one warm-up pair and reversed the launch order after each pair. It verified all 128 resource markers and the resource list returned by `/info.json`. Peak working set covers launch until this request. The additional memory sample follows the response. USS counts resident pages unique to the process. Private bytes measure committed private memory, including pages outside the working set.

The driver ran two series in opposite starting orders, with 12 measured pairs per series. The last row comes from two more series of ten pairs using two resources. Each run required all 100 stop/start cycles to load the child successfully.

| Median | Baseline | Updated | Change | Lower in pairs |
| --- | ---: | ---: | ---: | ---: |
| Peak working set, MiB | 78.10 | 73.37 | -6.1% | 24/24 |
| Working set at readiness, MiB | 78.10 | 73.37 | -6.1% | 24/24 |
| USS, MiB | 66.81 | 62.00 | -7.2% | 24/24 |
| Private bytes, MiB | 69.98 | 64.93 | -7.2% | 24/24 |
| Time to first response, ms | 692.92 | 669.44 | -3.4% | 19/24 |
| Process cycles to first response, millions | 2,061.48 | 1,995.25 | -3.2% | 19/24 |
| Native registration, ms | 309.05 | 297.72 | -3.7% | 19/24 |
| Script loading, ms | 184.31 | 175.49 | -4.8% | 20/24 |
| 100 resource restarts, ms | 397.55 | 373.89 | -6.0% | 16/20 |

The update saved 4.31–5.11 MiB of USS in individual startup pairs. The readiness improvement was smaller than the variation between individual runs. Two copies of the baseline executable produced 553 and 595 ms medians over four pairs in an earlier control. Some phases preceding native registration took longer on the updated build. Median discovery went from 28.30 to 29.04 ms and manifest loading from 10.54 to 10.98 ms. VM creation took 15.52 and 15.40 ms.

Both restart series had lower medians. Restart CPU cycles fell from 1,416 to 1,315 million per 100 cycles. This restart fixture has two resources, so its peak working set changed much less, from 15.20 to 15.13 MiB.

In a separate mixed workload, 80 Lua resources created temporary strings and five Node workers started. Two workers also parsed large string tables. After two seconds, the driver measured the six processes, then required replies from all five JavaScript commands and one Lua command. Across eight alternating pairs, Rust USS fell from 48.01 to 44.65 MiB and combined USS from 125.46 to 122.19 MiB. Both fell in all eight pairs. Node USS was 77.53 and 77.52 MiB. Total private bytes fell from 163.17 to 159.84 MiB. Median startup to the UDP listener fell from 1,860 to 1,788 ms.

### Native and Lua controls

The six isolated workloads ran in 12 process pairs. Each process contributed nine measured batches of 5,000 iterations per case. The times below are medians of all 108 batches. The pair counts compare per-process medians. Checksums matched across both builds in every batch.

The entity probes pass handle zero. They cover argument conversion, lookup and the unavailable-target path. They do not measure RPC delivery or client replication. The first prototype checked tables twice and increased the time for a combined raw-field and metamethod probe from 5.899 to 6.340 ms. The final implementation avoids that second check and tests the two cases separately.

| Probe | Baseline ms | Updated ms | Time change | Faster pairs | Checksum |
| --- | ---: | ---: | ---: | ---: | ---: |
| Health, type, visibility and speed | 5.365 | 1.538 | -71.3% | 12/12 | 5000 |
| Two queries with a raw `__data` field | 4.827 | 3.730 | -22.7% | 12/12 | 5000 |
| Two queries with a `__data` method | 10.200 | 8.809 | -13.6% | 11/12 | 5000 |
| Vehicle colours and body health | 6.653 | 2.135 | -67.9% | 12/12 | 10000 |
| Standard named calls | 9.401 | 9.443 | +0.4% | 7/12 | 909119189 |
| Standard hash calls | 11.010 | 10.827 | -1.7% | 8/12 | 909124189 |

The standard pair benchmark ran twice in opposite launch orders. The paired column pools 18 batches per build. The follow-up repeated selected cases across 12 separate process pairs, giving 108 batches per build. Named and hashed probes here use 500 iterations. All 13 standard checksums agreed. Elapsed times come from the driver receiving the begin and end markers, so short batches include scheduling and pipe delivery.

| Workload | Paired ms | Follow-up ms | Checksum |
| --- | ---: | ---: | ---: |
| arithmetic | 0.1409 → 0.1520 (+7.9%) | 0.1472 → 0.1490 (+1.3%) | 1097952912 |
| hash | 3.0887 → 3.1326 (+1.4%) | — | 249328651 |
| convar | 10.0245 → 8.2827 (-17.4%) | 8.1399 → 7.7381 (-4.9%) | 600000 |
| state | 3.0844 → 2.8203 (-8.6%) | — | 25000 |
| simulation | 1.7108 → 1.2765 (-25.4%) | 1.2805 → 1.2980 (+1.4%) | 1420646235 |
| named | 1.1632 → 0.9580 (-17.6%) | 0.9361 → 0.9163 (-2.1%) | 735157013 |
| hashed | 1.1664 → 1.2630 (+8.3%) | 1.0520 → 1.0468 (-0.5%) | 735157513 |
| registry | 28.3886 → 26.1902 (-7.7%) | — | 155000 |
| kvp | 5.3407 → 5.0861 (-4.8%) | — | 165000 |
| kvpmutation | 18.0583 → 17.6308 (-2.4%) | — | 2001000 |
| kvpscan | 4.4907 → 4.0305 (-10.2%) | 3.7188 → 3.6359 (-2.2%) | 1493693568 |
| files | 436.1119 → 442.9684 (+1.6%) | — | 22000 |
| password | 325.0340 → 327.4271 (+0.7%) | — | 3 |

The 500-iteration hash probe rose 8.3% in the standard suite and fell 0.5% in the repeat. Arithmetic remained 1.3% slower in that repeat. The file and password medians also rose slightly in the standard suite. A separate TCP control collects another set of 13 Lua checksums at startup. They all matched. Those startup samples are kept separately in the observations.

Two longer series used the same three logical CPUs in opposite starting orders. Each probe below contributed 216 batches per build. The larger math slowdown of the intermediate build did not persist. Named calls were 0.22% slower, with each build faster in 12 of 24 process pairs.

| Probe | Iterations | Baseline ms | Updated ms | Faster pairs |
| --- | ---: | ---: | ---: | ---: |
| Simulation | 100,000 | 4.563 | 4.558 | 11/24 |
| GetConvarInt | 50,000 | 13.784 | 13.384 | 20/24 |
| Named | 5,000 | 7.594 | 7.611 | 12/24 |
| Hashed | 5,000 | 8.814 | 8.753 | 13/24 |
| KVP scan | 900 | 9.473 | 9.371 | 16/24 |

### Loopback HTTP controls

Each standard case combines 14 trials per build from both launch orders. Latency is the median of the individual trial p95 values.

| Connection mode and workers | Requests/s | p95 ms |
| --- | ---: | ---: |
| keep_alive/1 | 4,707 → 4,721 | 0.256 → 0.267 |
| keep_alive/8 | 6,103 → 6,189 | 2.446 → 2.396 |
| keep_alive/32 | 5,600 → 5,546 | 11.573 → 11.538 |
| new_tcp/1 | 243 → 223 | 15.613 → 15.693 |
| new_tcp/8 | 3,283 → 3,563 | 3.255 → 3.135 |
| new_tcp/32 | 3,470 → 3,433 | 14.614 → 14.529 |

Keeping already established connections open across 32 measured trials per build gave 4,620 → 4,564 requests/s with one worker, 5,657 → 5,660 with eight and 5,324 → 5,314 with 32. The corresponding p95 latencies were 0.248 → 0.251, 2.712 → 2.691 and 11.433 → 11.404 ms. At eight workers the fresh TCP control with 200 requests per worker measured 3,486 → 3,505 requests/s and p95 of 3.223 → 3.273 ms.

Opening a new connection for every request with one worker was slower in both standard launch orders. A separate 16-trial check on empty servers also saw a drop, from 204 to 174 requests/s. Median trial p95 for connection setup alone was 14.898 → 14.906 ms and total p95 was 15.668 → 15.725 ms. The p95 after connecting moved in opposite directions between the two runs, 0.853 → 0.916 and 0.888 → 0.862 ms.

The single-worker drop did not repeat in a four-process control. Two byte-identical copies of the baseline measured 163.5 and 168.5 requests/s, and two of the update measured 180 and 161. Pooled medians were 165.5 → 169 requests/s with total p95 of 15.853 → 15.740 ms. Post-connect p95 was 0.933 → 0.943 ms. The RAM reduction is consistent across the tested fixtures. The HTTP measurements do not establish a general speedup or rule out a slowdown for short-lived connections.

### Behavior checks

All 676 enabled Rust tests passed in both debug and release, with 136 ignored in each profile. The 48 Python tests, native inventory, format check and Clippy also passed. The count-hook tests compare results, lines and local variables with ordinary dispatch at 15 hook intervals. Additional cases include a large positive modulus with negative input, a live remainder in a separate register and fractional input. The floor tests compare the numeric shortcut with a two-argument call that uses the ordinary Lua math library. They cover signed zero, negative fractions, the integer limits, infinity and NaN. A separate local check compared the result type and value of 20,000 double bit patterns from a deterministic generator, treating two NaNs as equal.

The release builds matched all 63 records and all six completion groups in `tests/native-parity.toml`. This was a comparison between Rust builds. A comparison against the baseline integer parser also matched 265,793 inputs for both the numeric result and the recognized prefix. It covered the empty input, all one- and two-byte inputs and 200,000 generated byte strings with signs, whitespace, overflow and binary suffixes. Additional startup tests cover VM isolation, recursive metamethods, native error hashes, signed integer truncation, float bits and binary strings.

### Reproduce the memory comparison

Build each revision with `cargo build --release --locked --bin fxserver-rust` and save the two executables as `before.exe` and `update.exe`. Run the updated drivers from the repository root with Node on PATH and psutil installed. Keep assertions enabled. Both processes must use the same OneSync dictionary if one is configured.

```powershell
python -B tools/benchmarks/resource_startup.py memory.json before.exe update.exe --cases lua128 --rounds 12 --process-memory
python -B tools/benchmarks/runtime_paths.py restart.json before.exe update.exe --cases restart --rounds 10
python -B tools/benchmarks/http_stability.py calls.json before.exe update.exe --lua-control --lua-cases entity entitytable entitymeta entityrpc named hashed --native-iterations 5000
python -B tools/benchmarks/rust_pair_benchmark.py forward.json before.exe update.exe
python -B tools/benchmarks/rust_pair_benchmark.py reverse.json update.exe before.exe
python -B tools/benchmarks/node_memory.py before.exe update.exe --rounds 8
python -B tools/benchmarks/http_stability.py established.json before.exe update.exe --established
python -B tools/benchmarks/runtime_paths.py restart-reverse.json update.exe before.exe --cases restart --rounds 10
python -B tools/benchmarks/resource_startup.py memory-reverse.json update.exe before.exe --cases lua128 --rounds 12 --process-memory
python -B tools/benchmarks/rust_pair_benchmark.py tcp.json update.exe before.exe --tcp-control
python -B tools/benchmarks/http_stability.py stable-reverse.json update.exe before.exe --established
python -B tools/benchmarks/http_stability.py extra-lua.json update.exe before.exe --lua-control --lua-cases arithmetic convar simulation named hashed kvpscan
python -B tools/benchmarks/http_stability.py fresh.json before.exe update.exe
python -B tools/benchmarks/http_stability.py fresh-reverse.json update.exe before.exe
```

For the identical-build controls, copy `before.exe` to `mirror.exe`. Run the paired startup command with four rounds and the restart command with three rounds. Run the standard pair benchmark once with those same two files. For the four-process control, also copy `update.exe` to `latest.exe`. Run `python -B tools/benchmarks/http_stability.py tcp-copies.json before.exe update.exe latest.exe mirror.exe`.

The longer Lua control used a separate Python process with affinity restricted to logical CPUs 6, 8 and 10. Run this from the repository root on Windows with those logical CPUs available. The two passes reverse the starting order. The combined result contains 216 batches per build and probe.

```python
import json
import sys
from dataclasses import replace
from pathlib import Path
import psutil

sys.path.insert(0, "tools/benchmarks")
import http_stability as controls

psutil.Process().cpu_affinity([6, 8, 10])
for key, n in {"simulation": 100000, "convar": 50000, "kvpscan": 900}.items():
    controls.LUA_PROBES[key] = replace(controls.LUA_PROBES[key], iterations=n)
binaries = [Path(name).resolve() for name in ("before.exe", "update.exe")]
for index, order in enumerate((binaries, binaries[::-1])):
    result = controls.measure_lua(order, 5000, ["simulation", "convar", "named", "hashed", "kvpscan"])
    Path(f"fixed-{index}.json").write_text(json.dumps(result))
```

## Private panel cache on Windows

The [observations](observations/2026-12-17/windows-txadmin-cache.json) compare two Windows 38790 packages on the same Ryzen 5 5500 host described [below](#windows-portable-startup-on-december-17). The baseline was built from `19996c23`, which has the same server sources as `064f00a3`. The updated package comes from `04d16762`. It includes the [CFG change](#startup-configuration-aliases) from `a8709a76` and parallelizes static compression during private dashboard startup. The profile uses no CFG aliases. Both versions already skip the startup public IP lookup.

The monitor still checks its input paths and limits and reads the selected files in order. It now runs up to four instances of its own gzip compressor concurrently, retaining the original file order. It waits for the entire cache before serving it. No assets are written to disk by the hook. A missing or ambiguous replacement site, a compression error or an exceeded scan deadline fails preparation.

The driver installed each executable once in a separate disposable directory, then started the same installations in 12 pairs, reversing the order every pair. No restart downloaded anything. The launcher used three setup workers, a local profile, automatic game startup, verbose monitor output and game startup profiling. Times for the panel and game start at launcher process creation. Two HTTP clients read the full responses and require a successful txAdmin page and the expected game resource list. The static cache time comes from the monitor log. These intervals overlap.

| Restart metric | Baseline median ms | Updated median ms | Change | Updated faster |
| --- | ---: | ---: | ---: | ---: |
| Setup | 110 | 110 | 0% | 2/12 |
| Prepare 69 static files | 226.5 | 169 | −25.4% | 12/12 |
| Panel `/` | 1,109.5 | 1,070.5 | −3.5% | 11/12 |
| Game `/info.json` | 1,266 | 1,219 | −3.7% | 8/12 |

The panel medians were the same in both orders. The median within-pair saving was 46 ms. Game readiness varied by order, from 1,266 → 1,273.5 ms with the baseline first to 1,273.5 → 1,125 ms with the update first. Windows polling times are quantized at roughly 16 ms. This measures a local HTTP client, without browser rendering or a signed FiveM join.

The single fresh installation of each build took 6,590 → 8,420 ms for setup, 16,906 → 18,110 ms through the panel and 17,375 → 18,453 ms through the game. The Cfx download took 1,557 → 2,291 ms and extraction took 2,468 → 4,095 ms. These two observations show no fresh-install speedup. The timed restart series excludes fresh downloads, a diagnostic that timed out during compilation and an interrupted trial in which the HTTP client received its own request. The driver now closes self-connected sockets before sending a request.

After the two installation measurements the driver fetched all 69 allowed static files with identity and gzip encoding, 138 responses per build. Every body matched its installed source after decoding. The SHA-256 over the ordered response digests also matched across builds, including the compressed bytes. The game advertised txAdmin 8.1.3 and `hardcap`, `monitor` and `rust_spawn` in all 26 launches.

### Game-only controls

The [two launch orders](observations/2026-12-17/windows-txadmin-controls.json) used 18 Lua and 14 HTTP observations per case and build. All 13 Lua checksums matched across both orders. Median batches of 500 named calls took 0.8205 → 0.7778 ms and 500 hashed calls took 0.9438 → 0.8894 ms. The combined registry probe took 20.320 → 20.192 ms. The arithmetic control rose from 0.0859 to 0.0943 ms.

| Local HTTP workload | Requests/s before → after | p95 ms before → after |
| --- | ---: | ---: |
| Keep-alive, 1 worker | 5,910 → 5,841 | 0.190 → 0.187 |
| Keep-alive, 8 workers | 7,391 → 7,434 | 2.007 → 2.050 |
| Keep-alive, 32 workers | 7,067 → 7,090 | 9.380 → 9.392 |
| Fresh TCP, 1 worker | 1,078 → 1,110 | 0.519 → 0.568 |
| Fresh TCP, 8 workers | 4,309 → 4,237 | 2.584 → 2.626 |
| Fresh TCP, 32 workers | 4,261 → 4,272 | 11.356 → 11.436 |

These controls exercise the embedded game host directly. They bypass the monitor and are sensitive to host and client scheduling.

### Startup configuration aliases

[Ten alternating pairs per case](observations/2026-12-17/windows-cfg-aliases.json) used the two packages' embedded game hosts directly. Each `+exec` names the same 950 KiB file with another leading `./`. A deliberately invalid TCP endpoint after all commands ends each process at validation, before networking. The driver distinguishes that endpoint error from the earlier byte-limit error. Bytes are Windows process read counters, including any other reads, and elapsed time includes process startup.

| Names | Baseline bytes | Updated bytes | Median ms before → after | Validation reached |
| ---: | ---: | ---: | ---: | --- |
| 0 | 0 | 0 | 90.25 → 92.62 | Both |
| 1 | 972,800 | 972,800 | 101.63 → 96.09 | Both |
| 8 | 7,782,400 | 972,800 | 102.98 → 95.16 | Both |
| 9 | 8,388,609 | 972,800 | 107.58 → 96.25 | Updated only |

The old loader read one byte beyond its 8 MiB budget to detect overflow. Every ninth alias failed there. The new loader validates each requested path before reusing parsed commands by canonical path. Only the first read consumes the file's byte budget. The 1 MiB per-file limit, 8 MiB total, name count, replay command count, depth and cycle checks remain in force. The startup tests verify all nine interleaved markers and nine file commands in order, a cycle through another spelling, a restricted resource reference after a permitted read, one oversized input and nine distinct files. The nine-name timings include different validation outcomes.

Use the [Windows build instructions](#windows-portable-startup-on-december-17) for both revisions. Copy the two embedded `package\escrow-host.exe` files to `before.exe` and `update.exe` for direct game tests.

```powershell
python -B tools/benchmarks/portable_install.py restarts.json .\update\FXServer.exe --restart-baseline .\before\FXServer.exe --rounds 12
python -B tools/benchmarks/runtime_paths.py cfg.json .\before.exe .\update.exe --rounds 10 --cases aliases0 aliases1 aliases8 aliases9
python -B tools/benchmarks/rust_pair_benchmark.py forward.json .\before.exe .\update.exe
python -B tools/benchmarks/rust_pair_benchmark.py reverse.json .\update.exe .\before.exe
```

## Windows portable startup on December 17

The [Windows measurements](observations/2026-12-17/windows-portable.json) compare packaged Rust launchers built from `51e6690d` (Windows 38781, txAdmin 8.1.2) and `19996c23` (38790, 8.1.3). The machine ran Windows 11 Pro 10.0.26300 on a Ryzen 5 5500 with 12 logical processors. Both packages used Rust 1.100.1 in release mode. The unlicensed local profile used OneSync, eight slots and a disposable administrator. No browser, signed client, database, Escrow or live server data participated.

### Direct installations

The [Windows driver](../tools/benchmarks/portable_install.py) ran three rounds with three setup workers. Each round installed the current package in a fresh directory and restarted it. In another directory it installed the previous package, restarted it and upgraded by replacing the launcher. Round two reversed the order of these sequences. All 15 launches returned HTTP 200 on both endpoints. All three upgrades kept the original dashboard host under `txRuntime.38781` and installed a different host. The game CFG hash and a marker in `txData` survived every run.

| Median, ms | Setup | Panel / | Game /info.json | Game transport |
| --- | ---: | ---: | ---: | ---: |
| 38781 fresh | 5,620 | 13,391 | 14,078 | 519 |
| 38781 restart | 170 | 2,281 | 2,484 | 51 |
| 38790 fresh | 5,930 | 11,922 | 12,484 | 458 |
| 38790 restart | 180 | 2,281 | 2,422 | 62 |
| 38781 → 38790 upgrade | 4,520 | 9,313 | 9,797 | 391 |

The panel and game columns both start at process launch. Two independent requests poll the private panel and game ports about every 15 ms until each complete HTTP 200 response arrives. Python's monotonic clock reported 15.625 ms resolution. The driver checks the panel HTML and the game's `hardcap`, `monitor` and `rust_spawn` list. All reported txAdmin versions matched their packages. Profile creation and network selection precede timing. Setup is the launcher's own elapsed time, rounded to 10 ms. Transport is relative to the game process. The columns overlap.

On a 38790 restart the launcher spent 180 ms on setup. The median difference between the panel time and the reported setup duration was 2,101 ms. The game responded another 141 ms after the panel. On a fresh install these gaps were 5,852 ms and 532 ms. They are medians of differences within runs. The first gap includes process startup and work outside the setup timer. It cannot all be attributed to txAdmin.

Fresh game readiness took 1,594 ms less at the median with the new package, while setup took 310 ms longer. The new package reached game readiness first in two of three fresh pairs and two of three restart pairs. Upgrade times ranged from 8,860 to 13,547 ms. The two packages differ in runtime, dashboard and launcher code. These observations cannot isolate a single change.

| Stage, median ms | 38781 fresh | 38790 fresh | Upgrade | 38790 restart |
| --- | ---: | ---: | ---: | ---: |
| Cfx download | 1,418.1 | 1,601.1 | 892.0 | — |
| Cfx archive verification | 29.9 | 35.0 | 30.9 | — |
| Extraction | 3,500.7 | 3,043.5 | 2,756.4 | — |
| Dictionary download | 106.7 | 108.7 | — | — |
| Dictionary verification | 22.3 | 20.7 | 0.1 | 0.1 |
| Node download | 1,488.6 | 1,611.3 | — | — |
| Node verification | 76.6 | 72.8 | 71.4 | 72.9 |
| Dashboard resources | 689.3 | 792.2 | 743.2 | 88.2 |
| Game host installation or check | 155.3 | 146.2 | 128.3 | 13.2 |

The 21 direct downloads completed without retries. The Cfx archives were 44,998,923 and 45,071,051 bytes respectively. Each fresh installation also downloaded a 409,662-byte OneSync header and a 99,791,176-byte Node 26.14.0 executable. Upgrades downloaded only the new Cfx archive. Restarts made no setup downloads. The raw file includes each attempt's offset, bytes written and duration. Parallel stages overlap.

With `FXSERVER_STARTUP_PROFILE=1`, the current game attributed a median 434.9 ms to resource startup on fresh installations and 54.3 ms on restarts. Asset work accounted for 389.4 and 35.4 ms respectively. The two profiled resources were `monitor` and `chat`. The active list also includes built-ins and excludes the inactive chat resource.

### Real downloads with two or three workers

Each trial used an empty installation directory and the same packaged 38790 executable. With `FXSERVER_SETUP_WORKERS=2`, the dictionary finishes before Node starts. With three workers, the dictionary and Node can run concurrently. In both cases the runtime download and extraction run alongside the dependencies. Each round exercised both settings with and without a shared downstream target of 8 MiB/s. Round two reversed all four trials.

A [loopback tunnel](../tools/benchmarks/setup_link.py) forwards the installer's HTTPS connections to the three pinned download hosts. It leaves TLS and archive validation with the installer. Both profiles use the same physical internet connection. The slower profile delays inbound encrypted data. It simulates a shared bandwidth constraint without introducing a second ISP or synthetic file bodies. Counts include downstream TLS traffic. The driver requires all three downloads and rejects runs where fewer bytes pass through the tunnel than the installer writes.

The driver samples roughly every 100 ms through game readiness, including verification and extraction. CPU covers the installer and its threads, with 100% equal to one logical processor. It excludes child processes and the Python driver. Disk counters cover all physical drives on the machine and include unrelated I/O. Short network samples can exceed the target because of chunking and clock resolution. The raw data keeps each trial's peaks.

All 12 installs reached both endpoints and all 36 downloads completed on the first attempt. Times are medians of three trials in seconds. The last four columns give the highest observed sample across each group of trials. Disk and TLS rates are in MiB/s.

| Link | Workers | Setup | Panel | Game | CPU % | Disk read | Disk write | TLS in |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 8 MiB/s target | 2 | 22.15 | 27.219 | 27.719 | 353 | 67.12 | 97.01 | 10.08 |
| 8 MiB/s target | 3 | 21.90 | 27.406 | 27.921 | 315 | 403.67 | 387.90 | 9.97 |
| Uncapped | 2 | 5.36 | 14.328 | 14.844 | 332 | 28.09 | 391.95 | 141.43 |
| Uncapped | 3 | 5.76 | 14.812 | 15.328 | 344 | 22.97 | 338.25 | 143.85 |

On the slower link, Node downloads took 20.24–20.65 s. The median setup time was 250 ms shorter with three workers, though two workers finished setup first in two of three rounds. Uncapped, two workers finished setup first in all three pairs by 330–400 ms. Game readiness varied from 8.47 to 15.73 s uncapped, and two workers reached it first in two of three pairs on each link. The differences in panel startup were larger than the median differences between worker settings. The default remains three.

### Packaged game controls

The [control samples](observations/2026-12-17/windows-portable-controls.json) use copies of the game hosts embedded in the same packages. Each host ran first once and second once in `rust_pair_benchmark.py`. All 13 Lua checksums agreed across both orders. The median of 18 batches per build fell from 0.797 to 0.789 ms for 500 named iterations and from 0.952 to 0.918 ms for 500 hashed iterations. KVP enumeration rose from 3.195 to 3.346 ms. These controls compare existing builds. The measurement tools do not change production code.

| HTTP layout | Requests/s 38781 → 38790 | p95 ms 38781 → 38790 |
| --- | ---: | ---: |
| Persistent, 1 | 5,463 → 5,445 | 0.222 → 0.222 |
| Persistent, 8 | 7,119 → 7,111 | 2.109 → 2.118 |
| Persistent, 32 | 6,671 → 6,618 | 9.697 → 9.868 |
| New TCP, 1 | 391 → 436 | 15.664 → 15.560 |
| New TCP, 8 | 4,055 → 4,137 | 2.7245 → 2.7225 |
| New TCP, 32 | 4,041 → 3,982 | 12.093 → 12.097 |

Each HTTP column uses the median of 14 loopback trials per build and layout. The throughput and p95 medians are independent. The Python client and game hosts shared the machine.

### Reproduce the Windows runs

Build each revision with its matching [Cfx bridge](svadhesive.md) and `tools/packaging/package-windows.ps1 -SingleFile -Destination <new directory>` in PowerShell 7. Use the same Windows machine, Python 3.12 with `bcrypt` and `psutil`, and the driver from this revision. The worker comparison requires actual downloads, so use a machine without an installed copy of the exact pinned Node build. The two sets of trials transfer about 2.6 GiB. Keep other workloads idle.

The revision `268c3ec8` also provides an isolated UDP check. Both embedded hosts returned the expected loopback `getinfo` challenge in a separate single-resource run. The HTTP startup samples above exclude that check.

```powershell
python -B tools/benchmarks/portable_install.py direct.json .\current\FXServer.exe --previous .\previous\FXServer.exe --rounds 3
python -B tools/benchmarks/portable_install.py workers.json .\current\FXServer.exe --compare-workers 8 --rounds 3
Copy-Item .\previous\package\escrow-host.exe .\before.exe
Copy-Item .\current\package\escrow-host.exe .\after.exe
python -B tools/benchmarks/rust_pair_benchmark.py forward.json .\before.exe .\after.exe
python -B tools/benchmarks/rust_pair_benchmark.py reverse.json .\after.exe .\before.exe
pwsh -File tools/benchmarks/portable_startup.ps1 -GameOnly -Previous .\before.exe -Executable .\after.exe
```

## Private txAdmin startup on December 17

The [startup samples](observations/2026-12-17/txadmin-startup.json) separate archive preparation from a prepared runtime starting a game. The experiments used Linux x86-64 on a shared cloud host, a four-CPU quota and Rust 1.100.1 release builds. The parent revision was `51e6690`. These measurements exclude network transfer, Windows DLL loading, license checks, a database and connected players. Do not add the independent medians to estimate Windows startup.

### Archive preparation

Seven alternating pairs after one warm-up pair installed the same official 45,071,051-byte Windows Legacy 38790 archive into new temporary directories. The previous extractor ran the two solid blocks in sequence. The new extractor buffers the first compressed block and decodes it alongside the second. It still verifies the complete SHA-256 before extraction and applies safe path resolution to each entry.

| Median duration | Sequential | Parallel |
| --- | ---: | ---: |
| Extraction | 2505.8 ms | 2387.6 ms |
| Verification through dashboard resource preparation | 2579 ms | 2455 ms |

Preparation was faster in seven of seven pairs. This measures a fresh destination with the verified download available locally. It excludes staging the archive in the cache and starting Node. The comparison used the 38790 pins and resource lists on both sides, before adding the 38781 migration. To repeat, run the ignored `installs_verified_dashboard_from_real_archive` test with `CFX_RUNTIME_ARCHIVE` set. For the sequential control use the `extract_verified` implementation from `51e6690` with the same archive, pins and test.

### Game startup through txAdmin

Each of six rounds reversed the order of three configurations. Discard the first round. Node 22.24.0 launched the original monitor entry point with a fresh private profile, a synthetic administrator, OneSync and an eight-slot local server. HTTP polling ran every 15 ms from process launch. Both endpoints returned HTTP 200 in all measured launches. Each game listed `hardcap`, `rust_spawn` and `monitor` and reported the expected txAdmin version.

| Median time from Node launch | Panel / | Game /info.json |
| --- | ---: | ---: |
| 38781 and 8.1.2 with the previous launcher | 728 ms | 926 ms |
| 38790 and 8.1.3 rejecting each staggered IP request | 629 ms | 2450 ms |
| 38790 and 8.1.3 skipping the startup IP lookup | 735 ms | 849 ms |

The intermediate control rejected the five 8.1.3 IP services in the HTTPS agent using `setImmediate`. txAdmin schedules the requests 500 ms apart and waits before starting the game. The final private launcher skips that one lookup in memory. All five game starts beat the intermediate control. Compared with 8.1.2 the panel median rose 7 ms and the game median fell 77 ms. The samples overlap. The original Cfx dashboard host and public dashboard mode were outside this test.

Use a trusted extracted artifact in `$work/txRuntime`, a matching verified OneSync dictionary and Python with `bcrypt`. The [Linux probe](../tools/benchmarks/txadmin_startup.py) creates a disposable account, loader adapter and profile. It forwards the arguments that txAdmin normally sends to the Alpine loader to the Linux Rust executable. It never uses an existing administrator account. Use the matching launcher, setup tool, game and artifact for the previous revision.

```sh
cargo build --release --locked --bin portable-setup --bin fxserver-rust
cp target/release/fxserver-rust "$work/fxserver-rust.exe"
setup="$PWD/target/release/portable-setup"
(cd "$work" && "$setup" dashboard-resources)
python3 -B tools/benchmarks/txadmin_startup.py "$work/txRuntime" target/release/fxserver-rust "$work/onesync-dictionary.bin" --node "$node22"
CFX_RUNTIME_ARCHIVE="$archive" cargo test --release --locked --bin portable-setup installs_verified_dashboard_from_real_archive -- --ignored --nocapture
```

### Game runtime controls

The [raw controls](observations/2026-12-17/txadmin-controls.json) use the same host and two release binaries, with each binary starting first once. These standalone checks isolate the game from txAdmin. Each of the 13 Lua checksums matched across both orders. The tables pool 18 samples per Lua probe and 14 trials per HTTP setting per binary. The p95 column reports the median of the per-trial p95 latencies.

| Lua batch | Before → after in ms |
| --- | ---: |
| arithmetic | 0.036 → 0.039 |
| hash | 2.024 → 2.042 |
| convar | 5.454 → 5.521 |
| state | 1.794 → 1.786 |
| simulation | 1.269 → 1.289 |
| named | 0.690 → 0.628 |
| hashed | 0.759 → 0.767 |
| registry | 16.726 → 15.818 |
| kvp | 3.236 → 3.289 |
| kvpmutation | 6.699 → 6.867 |
| kvpscan | 2.825 → 3.206 |
| files | 17.166 → 17.263 |
| password | 419.447 → 413.467 |

| HTTP mode and workers | Requests/s before → after | p95 ms before → after |
| --- | ---: | ---: |
| keep_alive/1 | 11906 → 13488 | 0.154 → 0.161 |
| keep_alive/8 | 8579 → 8377 | 1.944 → 2.158 |
| keep_alive/32 | 7714 → 7483 | 9.861 → 10.825 |
| new_tcp/1 | 7028 → 6468 | 0.253 → 0.276 |
| new_tcp/8 | 4935 → 4909 | 2.706 → 2.788 |
| new_tcp/32 | 4284 → 4396 | 13.600 → 13.379 |

Several workloads slowed down, including KVP scans and HTTP with eight workers. HTTP results varied by run order. With eight persistent connections the candidate delivered 7,857 requests/s against 7,989 in the first run and 8,946 against 8,779 in the reverse run. These controls do not establish an overall gameplay or throughput improvement.

```sh
python3 -B tools/benchmarks/rust_pair_benchmark.py forward.json "$before" "$after"
python3 -B tools/benchmarks/rust_pair_benchmark.py reverse.json "$after" "$before"
```

## Linux release experiments

The starting point was `dev` at `f18199c`. Tests ran on the same shared Linux host. The server still scans for duplicate joins and limiter eviction. These experiments isolate the queue and limiter cost. Neither measures HTTP throughput or Lua native execution speed.

### Admission queue

The temporary candidate maintained a socket address set for waiting and active peers, a token set for waiting peers and a FIFO deque with cancellation by position. Activation released the waiting token. Rejections, timeouts and disconnects released the relevant reservations. Both builds passed the five admission checks covering duplicate rejection, tail rejoin, invalidated sessions, handshake send and slot failures, and reuse of a connected peer's address after disconnect.

At 1,024 requests, median enqueue time over five trials fell from 6,337 to 1,123 µs. Cancelling alternate requests took 1,136 and 1,161 µs respectively. Five alternating pairs of full ENet runs took 1.81, 1.83, 1.26, 1.10 and 2.16 s for the scan versus 1.45, 1.93, 1.87, 2.47 and 1.75 s for the index. Every run verified 1,000 connected peers and 4,000 distinct object grants. Compilers were also active. The faster isolated enqueue did not translate into a consistent reduction in total elapsed time.

After compilation finished, another six pairs alternated launch order with the same executables. All 12 trials passed. Median elapsed time from process start to exit was 882.3 ms for the scan and 905.5 ms for the index. Median CPU time was 303.4 versus 317.7 ms and median peak RSS was 35,672 versus 35,982 KiB. Measurements used a monotonic clock and Linux `wait4` around each test binary.

```sh
cargo test --locked --bin fxserver-rust admission_burst
cargo test --release --locked --bin fxserver-rust measure_admission_burst -- --ignored --nocapture
cargo test --release --locked --bin fxserver-rust big_mode_thousand_enet_connections -- --ignored
```

The retained burst probe measures the scan and the alternative data structures separately. The full admission test uses the production queue. Only the temporary build integrated the alternative in the host.

### HTTP peer eviction

The ordered probe now falls back to the first peer in hash map iteration order when multiple peers have the oldest timestamp. A separate test checked 1,000 tied replacements. The timed run used distinct timestamps, 4,000 inserts, 1,000 refreshes and 1,000 new addresses at capacity. Both limiters retained exactly the expected 4,000 of 5,000 addresses. The resource route returned 200 with body `1`, 200 with `2`, 429 with `Rate limit exceeded.` and 200 with `3`. Rejection skipped Lua execution.

| Time inside the guard, median p50 / p95 in ns | Scan | Ordered |
|---|---:|---:|
| Metrics fill | 60 / 150 | 140 / 290.5 |
| Metrics refresh | 80 / 215 | 260 / 441 |
| Metrics eviction | 43,294 / 69,808 | 310 / 536 |
| Resource HTTP fill | 350.5 / 490.5 | 461 / 761.5 |
| Resource HTTP refresh | 375.5 / 501 | 596 / 901 |
| Resource HTTP eviction | 8,873 / 14,521 | 696.5 / 987 |

Measurements exclude acquisition and release of the metrics mutex and the resource startup state read guard. Across ten pairs with alternating launch order, the two probes together took median child CPU times of 77.305 and 21.801 ms, wall times of 100.126 and 34.897 ms, and peak RSS of 14,724 and 15,098 KiB. These use Linux `wait4` and monotonic elapsed time around the test executable, excluding Cargo. Other builds ran concurrently. The ordered index helped saturated churn and added time to every ordinary update.

```sh
cargo test --locked --test native_startup resource_http_limits
cargo test --release --locked --bin fxserver-rust ordered_eviction_preserves_scan_order
unset FX_TEST_ORDERED_EVICTION
cargo test --release --locked --bin fxserver-rust profile_peer_eviction -- --ignored --nocapture --test-threads=1
FX_TEST_ORDERED_EVICTION=1 cargo test --release --locked --bin fxserver-rust profile_peer_eviction -- --ignored --nocapture --test-threads=1
```

### Vehicle replay

Set `FX_ONESYNC_DICTIONARY` to the absolute path of the pinned dictionary. Run the synthetic load on loopback with default assets.

```sh
export LOAD_PLAYERS=256 LOAD_GROUP=16 LOAD_SECONDS=8 LOAD_VEHICLES=1
cargo test --release --locked --test server_administration active_onesync_load -- --ignored --nocapture
LOAD_WALK=1 LOAD_WORKERS=4 cargo test --release --locked --test server_administration active_onesync_streaming -- --ignored --nocapture
cargo test --release --locked --bin fxserver-rust only_removals_newer_than_the_vehicle_update_reach_observers
```

Both workloads exercised removal before creation, a generation change, ownership transfer and return, and a delayed takeover. Dropping the first removal acknowledgment produced exactly two observed removals. The final generation and sector pairs were 15 / 413 and 14 / 412 with ownership restored. The walking run also verified 40,960 movement acknowledgments, 4,096 Lua replies, 2,048 damage events and 2,304 files. The separate replication test inspected the pending removals directly in both modes. A wrong generation left the retry queued and the correct acknowledgment drained it. [Client coordinates and visible removal](../testing.md#two-clients-and-a-late-join) still need live comparison.

The [handoff regression](../tests/server_administration/vehicle_replay.rs) also sends the first owner's old sector 412 immediately after the observer sees the new owner's sector 413. The packet carries an update to a second vehicle as a delivery marker. At `7728530ef` the eight-peer run saw the old position replace the new driver's position. After closing the previous owner's window on the new owner's first valid nonempty vehicle update, the observer saw the marker and retained sector 413 and the new owner. The [deterministic clone test](../src/server/onesync/replication/ownership/tests.rs) places the two packets 10 ms and 500 ms after transfer.

On Windows the eight-second release replay reached phase 11 with 8, 32 and 256 simulated peers. It received 1,280, 5,120 and 40,960 movement acknowledgements respectively. For 8 peers use `LOAD_GROUP=8`. Both 256-peer runs above delivered all 40,960 movement acknowledgements, 4,096 Lua replies and 2,048 damage events. The walking run also verified 2,304 files. All four runs saw two removals and the expected final generations, sectors and owner. These loopback tests check ordering and delivery. A live stock comparison of the delayed packet remains open.

### Portable and resource startup

See the [Windows package runs](#windows-portable-startup-on-december-17) for real downloads and automatic game startup through txAdmin. The following PowerShell probe measures the game separately with one resource. The stream probe requires trusted local copies of the two clothing packs.

```powershell
foreach ($workers in 2, 3) {
    $env:FXSERVER_SETUP_WORKERS = "$workers"
    pwsh -File tools/benchmarks/portable_startup.ps1 -Executable .\current\FXServer.exe -Previous .\previous\FXServer.exe
}
Remove-Item Env:FXSERVER_SETUP_WORKERS
python -B tools/benchmarks/resource_startup.py startup.json .\target\release\fxserver-rust.exe --streams .\pack1 .\pack2 --rounds 3
```

With two workers the dictionary and Node downloads run sequentially alongside runtime setup. The default three allow both to overlap. Use each attempt's bytes written, starting offset and elapsed time to distinguish retries from completed size. Preserve verification, extraction and dashboard logs. The isolated game measurement runs separately from dashboard HTTP startup. It waits for the single-resource profile and bound UDP port, then checks a loopback `getinfo` reply with a fresh eight-character challenge. This also covers Beta 3, which predates the transport-ready log line. The measured interval includes PowerShell socket setup and request time.

The resource profile ranks per-resource path checks and registry work separately from manifest reading, fingerprinting and evaluation. Shared directory enumeration is outside these per-resource times. Script initialization adds VM creation, native registration and scripts. Stream preparation includes scanning and pack/index work and is excluded from other asset time. The same stream command works on Linux. It reads peak resident memory from `VmHWM` in `/proc` and omits the Windows-only cycle count. A Linux release run used two synthetic resources, each with a startup script and 513 four-byte `.ydd` files. Three clean and reused rounds kept all 1,026 entries and the pack timestamps on reuse. Editing one file per pack changed the expected content. Deleting one per pack left 1,024 entries and returned 404 for both removed files. Peak RSS at readiness ranged from 18.14 to 18.66 MiB. These tiny files exercise cache behavior. Timings for the real clothing packs on Windows remain open.

## Windows mixed load on December 16

The [measurements](observations/2026-12-16/windows-load.json) include both five-minute series and executable hashes. All traffic stayed on a Windows 11 Core i7-13700H machine. The synthetic ENet peers exercised the game transport, Lua events and authenticated HTTP downloads. They do not measure GTA rendering, real internet capacity, player admission through Cfx or the txAdmin dashboard.

### One hour in one area

Each run kept 32 moving peers in the same area for 3,600 seconds. A separate connection joined at 30 seconds, disconnected and reused its identity every minute. The driver verified that the player count rose to 33 and returned to 32 each time. Four workers spread 12 download rounds across the first 90% of the run. Both servers completed all 60 joins and departures, 2,304,000 movement acknowledgements, 230,400 ordered Lua replies and 115,200 forwarded game events. Each verified all 3,456 files (3,224,371,200 bytes) by SHA-1.

| Metric | Baseline 8ae595e | OneSync and stream candidate |
|---|---:|---:|
| Lua round trip p50 / p95 / p99, ms | 0.8 / 2.2 / 3.5 | 0.9 / 2.4 / 3.9 |
| First and last five-minute working set, MiB | 27 → 28 | 37 → 37 |
| First and last handle count | 206 → 208 | 206 → 208 |
| Last private resident sample, MiB | 7.53 | 7.48 |
| Last private commit sample, MiB | 13.27 | 13.19 |
| Maximum Lua scheduler gap, ms | 51 | 53 |
| Server CPU, % of one logical CPU | 8.3 | 19.5 |

The candidate was an intermediate release build (`inline16`) with the OneSync changes and compact stream metadata. The later 128 KiB archive threshold and final managed host changes were absent. The two hour runs overlapped and compilation and other load trials ran concurrently. The higher candidate CPU and working set are visible in these runs. Their different driver CPU (13.7% and 20.6%) also warrants a separate comparison. The Windows host IPv4 UDP error counter stayed at zero throughout both runs. Per-socket kernel drops are unavailable on Windows and printed as -1. The ACK counts and artificial losses are measured separately.

The Lua probe records successive `Wait(0)` resume intervals in milliseconds from resource startup. This includes scheduling delays. Its five-minute windows start before the driver's three-second warmup. The driver measures event round trips in 0.1 ms bins from the active phase and drains for two seconds before the last sample. Process counters come from Windows process APIs. Additional psutil samples started at 802 s and 187 s respectively. The two additional handles stayed open through the last sample. No continuing increase in handles was observed.

For two short controls with the final game host, set the Windows driver affinity mask to `0xF0` and the game host to `0xF00` before the active phase. Use one download round and an eight-second rejoin interval. All eight runs finished with 28 MiB working sets, complete ACKs, replies and file checks. CPU varied substantially even on the same cores.

| Trials | Before CPU, % | Updated CPU, % | Before p99, ms | Updated p99, ms |
|---|---:|---:|---:|---:|
| 24 s, separate file names, before first then reversed | 16.8, 15.2 | 22.5, 21.8 | 3.3, 2.9 | 3.5, 3.3 |
| 18 s, same executable path, updated first then reversed | 7.3, 14.1 | 6.9, 10.8 | 1.9, 3.8 | 2.4, 3.6 |

Other profiles were running on the machine. The change in direction between controls leaves the CPU cost unresolved.

### Simulated links on Windows

For the [network model](#simulated-network-conditions) with 5 basis points of loss in each direction, peers used groups of 16. The extra identity rejoined every 15 seconds. The 256 and 1,000 peer runs used the 128 KiB archive candidate (`small16`). All players moved and stayed connected. Every script reply and game event arrived in order. All downloads matched their expected size and hash.

| Peers and build | Seconds | Movement ACKs / sends | Injected losses | Lua replies | Events | Files | Lua p95 / p99, ms |
|---|---:|---:|---:|---:|---:|---:|---:|
| 128 baseline | 90 | 230,161 / 230,400 | 916 | 23,040 | 11,520 | 1,152 | 133.2 / 141.0 |
| 128 candidate | 90 | 230,157 / 230,400 | 917 | 23,040 | 11,520 | 1,152 | 133.0 / 140.9 |
| 128 packaged host | 90 | 230,166 / 230,400 | 917 | 23,040 | 11,520 | 1,152 | 132.9 / 142.0 |
| 256 candidate | 100 | 511,499 / 512,000 | 1,936 | 51,200 | 25,600 | 4,608 | 134.8 / 143.5 |
| 1,000 candidate | 120 | 2,397,623 / 2,400,000 | 6,774 | 240,000 | 120,000 | 9,000 | 153.1 / 170.7 |

The 1,000-peer run delivered 8,396,800,000 bytes in 110.25 seconds including the pacing schedule. The server used 109.8% of one logical CPU. The earlier Linux simulation measured p95 / p99 of 136.8 / 149.7 ms at 1,000 peers with separate CPU budgets. The Windows times are higher. The hosts, duration and concurrent jobs differ.

### Reproduce the mixed load

Use the pinned dictionary from the Windows installation. Omit `LOAD_EXECUTABLE` to test the binary built by Cargo. The optional override accepts an absolute path to a separate game host for release comparisons.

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

In the same shell set `LOAD_WAN=1`, group 16, rejoin interval 15 and the player count and duration from the table. Use 8, 16 and 32 workers for 128, 256 and 1,000 peers respectively. Set download rounds to 1, 2 and 1 respectively. Run the same Cargo command. The Linux-only CPU pinning options require taskset.

## Windows memory with client assets

The release comparison uses `8ae595e` and `0b02ec1`. Build both with `cargo build --locked --release --bin fxserver-rust` and save them under equally long names, such as `before.exe` and `update.exe`. The [samples](observations/2026-12-16/windows-load.json) include the executable SHA-256 values. The package check used the game host inside the Windows distribution. The test did not run the full installer.

Stream metadata now keeps each SHA-1 in a fixed 40-byte array, validates the cached hex text and stores file names without spare capacity. The cache and wire representations stay the same. Client RPF archives of at least 128 KiB and serialized stream lists of at least 1 MiB use temporary read-only mappings when available. They fall back to resident bytes if a file cannot be created or mapped. HTTP configuration responses reserve space based on the serialized lists and copy the validated JSON fragments directly. The trade-off is extra temporary storage. Accessing a mapped page can bring it back into the working set.

### ESX and Qbox process trees

On the same Windows machine, follow the [ESX reproduction steps](esx-startup.md#reproduction) and use the 74-resource profile described below with a disposable MariaDB instance, OneSync and Node 26.14.0. Warm both executables and the stream index, then alternate launch order for five pairs. Sample four seconds after UDP readiness with psutil, including all three Node descendants. Check the resource count, warm one persistent connection and time 500 sequential `/dynamic.json` requests. The following numbers are medians. Working sets can double-count shared pages. USS counts only uniquely resident pages. The process trees exclude MariaDB, txAdmin and players.

| ESX metric | Before | Updated |
|---|---:|---:|
| Working sets, MiB | 269.46 | 251.14 |
| USS, MiB | 162.26 | 143.92 |
| Private commit, MiB | 191.66 | 174.00 |
| Peak game host working set, MiB | 114.85 | 105.76 |
| Readiness, ms | 1,169 | 1,197 |
| HTTP requests/s | 12,810 | 12,471 |
| HTTP p95, ms | 0.180 | 0.230 |

Two trial changes forced a collection in the database worker, immediately or at idle after 1.5 s. Neither yielded a repeatable saving across profiles. Neither is included. The final build retains the existing Node worker boundaries, heap limits and filesystem grants.

The separate Qbox recipe started 81 resources with six Node children. The NPWD schema check succeeded. With the same isolated database and one warmup per executable, sample each tree four, five and six seconds after the first successful `/info.json`. Take the median within each launch and then across three launches per build. The sum of working sets was 426.07 → 422.85 MiB, USS was 226.98 → 218.57 MiB and private commit was 343.84 → 335.41 MiB. The Rust host alone went from 112.62 to 105.31 MiB resident. The six Node workers went from 313.56 to 317.54 MiB. Readiness was 1.33 → 1.30 seconds. These were separate launch batches and the machine was also running other jobs. No player joined either framework.

### Clothing pack downloads

Start the ten local clothing resources with a warmed cache. Use an authenticated configuration request filtered to all ten names, then fetch every RPF and the first three stream paths per resource in sorted order. Check each body against its advertised SHA-1. The ten archives total 40,755,200 bytes and the 30 streams total 18,218,669 bytes. Across five pairs the configuration had the same 50,335 files, 11,065,157 bytes and normalized SHA-256 prefix `e0bd39a847401989`. The median repeated configuration request took 13.321 → 9.881 ms (13 requests after the first per launch).

Before the first request the game host working set fell from 47.66 to 34.40 MiB and USS from 34.56 to 21.46 MiB. Two seconds after six download passes the working set was 91.30 → 88.45 MiB and USS was 35.78 → 23.32 MiB. The smaller working-set difference after downloads reflects the cost of reading mapped data.

In five further pairs with 15 timed passes per launch, the median archive batch took 26.325 → 26.799 ms and the stream batch took 28.024 → 33.021 ms. Keeping both servers open and alternating the client request order for 60 passes after two warmups gave 22.263 → 21.951 ms and 25.611 → 26.724 ms for archives across the two launch orders. Streams took 15.670 → 15.830 ms and 16.616 → 22.852 ms. The repeated stream slowdown needs further profiling. The memory savings do not establish equal throughput.

### December 16 Lua and HTTP controls

Run `python -B tools/benchmarks/rust_pair_benchmark.py ab.json before.exe update.exe` and repeat in reverse order with `ba.json`. Both launch orders ran twice. All 13 Lua checksums matched. The first pair overlapped the Windows package build. It measured 0.572 → 0.565 ms for the named batch and 0.684 → 0.704 ms for hashes. Eight keep-alive workers measured 10,863 → 10,560 requests/s and p95 of 1.411 → 1.430 ms.

After compilation the repeated pair (`ab2`, `ba2`) measured 0.581 → 0.553 ms for 500 named calls, 0.657 → 0.638 ms for 500 hashed calls and 15.123 → 15.242 ms for the registry batch. The table pools the HTTP samples from this second pair. One-worker keep-alive throughput fell in both orders. At 32 workers the direction reversed. These are local Python client measurements.

| HTTP workload | Requests/s before → updated | p95 ms before → updated |
|---|---:|---:|
| Keep-alive, 1 worker | 14,616 → 9,657 | 0.129 → 0.137 |
| Keep-alive, 8 workers | 16,598 → 16,032 | 0.957 → 0.893 |
| Keep-alive, 32 workers | 16,025 → 16,252 | 4.319 → 4.084 |
| Fresh TCP, 1 worker | 83 → 79 | 26.176 → 25.986 |
| Fresh TCP, 8 workers | 5,151 → 4,666 | 1.698 → 1.764 |
| Fresh TCP, 32 workers | 7,871 → 7,790 | 6.064 → 6.091 |

## Lua registration, Node startup and RPF packaging

[Raw release measurements](observations/2026-12-15/resource-startup-dee379d.json) compare `e21005a` and `dee379d`. Times are medians in milliseconds. Change compares the two medians. The last column counts pairs in which the updated build took less time.

| Workload | Before | After | Change | Faster pairs |
|---|---:|---:|---:|---:|
| 128 Lua VMs, registration | 392.9 | 340.7 | -13.3% | 7/9 |
| 128 Lua VMs, script phase | 141.8 | 150.9 | +6.5% | 2/9 |
| 128 Lua VMs, ready | 749.1 | 694.5 | -7.3% | 7/9 |
| 100 Lua stop/start cycles | 380.9 | 333.6 | -12.4% | 7/7 |
| 128 VMs in runtime_paths, registration | 363.1 | 305.7 | -15.8% | 6/7 |
| 128 VMs in runtime_paths, profile total | 593.8 | 544.9 | -8.2% | 5/7 |
| Node 22, one script, first start to ready | 649.6 | 641.5 | -1.3% | 4/9 |
| Node 22, one script, repeat to ready | 627.4 | 436.6 | -30.4% | 9/9 |
| Node 22, eight scripts, repeat to ready | 1081.3 | 905.1 | -16.3% | 9/9 |
| Node 26, one script, first start to ready | 658.1 | 675.7 | +2.7% | 2/7 |
| Node 26, one script, repeat to ready | 637.3 | 455.9 | -28.5% | 7/7 |
| Node 26, eight scripts, repeat to ready | 1197.0 | 881.1 | -26.4% | 6/7 |
| 32 files, packaging | 12.7 | 12.9 | +1.2% | 3/9 |
| 32 files, ready | 124.2 | 125.8 | +1.3% | 5/9 |
| 256 files, packaging | 76.1 | 52.5 | -31.0% | 9/9 |
| 256 files, ready | 194.6 | 165.1 | -15.2% | 8/9 |
| 1024 files, packaging | 315.1 | 186.5 | -40.8% | 9/9 |
| 1024 files, ready | 434.8 | 308.4 | -29.1% | 9/9 |

Registration improved in both Lua fixtures. The script phase rose by 9.2 ms in the literal fixture and 8.7 ms in the separate runtime profile. The end-of-startup collection runs in that phase. The end-to-end gain in the literal fixture was 54.5 ms. All seven batches of 100 successful stop/start cycles finished sooner.

With an existing capability record, one JavaScript resource started 30.4% sooner on Node 22 and 28.5% sooner on Node 26. The first launch had no consistent benefit. The Node 26 first-start median increased by 17.6 ms. These cases measure the whole server including Lua registration. The results cannot isolate the time saved by skipping the probe alone.

All 256-file and 1,024-file pairs spent less time packaging. With the manifest counted as one more entry, the staging budget covered all 193 and 961 files beyond the open-file limit respectively. The 32-file layout fits entirely under the open-file limit and its packaging median rose by 0.15 ms.

### Startup memory and CPU

The table uses MiB for peak working set and millions of parent process cycles through readiness. The `_26` rows use Node 26. The other JavaScript rows use Node 22.

| Case | MiB before | MiB after | Million cycles before | Million cycles after |
|---|---:|---:|---:|---:|
| `lua128` | 81.73 | 77.22 | 2225.2 | 2032.7 |
| `node1_first` | 14.58 | 14.58 | 1425.0 | 1675.4 |
| `node1` | 14.53 | 14.55 | 1438.4 | 1001.5 |
| `node8` | 19.12 | 18.91 | 1658.2 | 1211.8 |
| `node1_first_26` | 14.54 | 14.59 | 1638.2 | 1944.6 |
| `node1_26` | 14.59 | 14.57 | 1590.6 | 1111.5 |
| `node8_26` | 19.16 | 18.87 | 1894.7 | 1314.5 |
| `rpf32` | 14.12 | 14.21 | 131.6 | 135.7 |
| `rpf256` | 14.21 | 14.79 | 356.9 | 275.7 |
| `rpf1024` | 14.31 | 15.16 | 1213.8 | 753.7 |

Peak working set fell by 4.52 MiB for the 128-VM Lua fixture and grew by 0.85 MiB for the 1,024-file archive. The first Node start now hashes the executable as well as running a probe. Parent cycles rose 17.6% on Node 22 and 18.7% on Node 26 for that case. Repeat starts used fewer parent cycles. Worker CPU time is excluded.

### Lua and HTTP controls

Each build ran first once and second once in `rust_pair_benchmark.py`. The table pools 18 observations per Lua workload and build. Times are milliseconds per batch. The named and hashed batches each use 500 iterations. All 13 workload checksums matched across both launch orders.

| Lua workload | Before | After | Change |
|---|---:|---:|---:|
| `arithmetic` | 0.162 | 0.159 | -1.6% |
| `hash` | 2.416 | 2.254 | -6.7% |
| `convar` | 6.855 | 6.715 | -2.0% |
| `state` | 2.177 | 2.128 | -2.3% |
| `simulation` | 1.323 | 1.208 | -8.7% |
| `named` | 0.858 | 0.788 | -8.2% |
| `hashed` | 0.960 | 0.930 | -3.2% |
| `registry` | 22.384 | 21.690 | -3.1% |
| `kvp` | 4.173 | 3.984 | -4.5% |
| `kvpmutation` | 13.870 | 13.437 | -3.1% |
| `kvpscan` | 3.335 | 3.458 | +3.7% |
| `files` | 330.777 | 337.758 | +2.1% |
| `password` | 307.106 | 307.557 | +0.1% |

The HTTP results pool 14 trials per layout and build. Throughput and the per-trial p95 latencies are summarized separately by their medians. The number after the slash gives the number of concurrent workers.

| HTTP layout | Requests/s before | Requests/s after | p95 ms before | p95 ms after |
|---|---:|---:|---:|---:|
| `keep_alive/1` | 4725 | 4252 | 0.232 | 0.234 |
| `keep_alive/8` | 6035 | 6137 | 2.412 | 2.496 |
| `keep_alive/32` | 5771 | 5774 | 11.082 | 11.221 |
| `new_tcp/1` | 163 | 175 | 15.911 | 15.950 |
| `new_tcp/8` | 3052 | 2968 | 3.270 | 3.244 |
| `new_tcp/32` | 3394 | 3455 | 14.333 | 14.349 |

The single-client keep-alive result varied with launch order. Launching the baseline first gave 4,677 → 4,712 requests/s. Reversing the order gave 5,204 → 3,185. Pooling both orders yielded a 10.0% decline. With eight new TCP connections in parallel throughput fell 2.7%. KVP enumeration and the file workload took 3.7% and 2.1% longer respectively.

A follow-up with `http_stability.py --established` measured the same `/dynamic.json` route on empty servers. It kept the connections open across trials. Each trial sent 1,024 requests at one, eight or 32 concurrent connections. Each build had 32 trials per layout across both launch orders. The large single-connection drop did not repeat under these conditions. These workloads differ in resource mix and connection setup. Neither comparison establishes a general HTTP speedup.

| Established connections | Requests/s before | Requests/s after | p95 ms before | p95 ms after |
|---:|---:|---:|---:|---:|
| 1 | 4942.5 | 4890.5 | 0.225 | 0.224 |
| 8 | 5965.5 | 5996.5 | 2.585 | 2.554 |
| 32 | 5533.0 | 5514.0 | 11.171 | 11.177 |

### Startup fixtures and verification

Both x64 Windows release builds came from the same dev history. The baseline was `e21005a`, including the Qbox fixes published during the investigation. The host ran Windows 11 Pro on a Ryzen 5 5500 with 12 logical processors and 16 GiB RAM, Rust 1.100.1 and Python 3.12.14. The tests used loopback, generated resources and no txAdmin, database or game clients. Other desktop processes shared the machine. The OS file cache was left enabled.

[resource_startup.py](../tools/benchmarks/resource_startup.py) measures process creation through the first parsed `/info.json` response. Each pair uses the same resource files, alternates executable order and starts fresh server processes. Each layout discards one initial pair. The driver checks discovery and active names, exact script marker counts and the startup profile. The stage totals omit work such as launching Node and waiting for the bridge. Stage and readiness medians are independent. Peak working set and CPU cycles cover the parent process only.

- The Lua fixture runs one literal script in each of 128 server-only resources. A compiler local to the script thread prepares fixed built-in chunks. The player query cache uses static native names to retain source names and line numbers. Each VM loads fresh closures with local callbacks. Scalar helpers capture their common globals once per factory. Automatic GC pauses during built-in registration and resumes before any resource code. The regular end-of-startup collection and resource memory and instruction limits stay in place.
- The JavaScript cases keep eight manifests and run one or eight scripts. The first-start case uses an empty server directory each time. The repeat cases retain each executable's server directory across launches. For Windows Node executables, a record stores SHA-256 over the executable bytes and a byte for the capability result. An empty cache overlaps hashing with the local Node probe. Subsequent processes check both possible digests. A mismatch triggers a new probe. Within a running process the script thread reuses the result while the file size and modification time match. No worker, script environment or permission grant is shared across resources. No other platforms were timed.
- Each RPF case serves the same 4 MiB payload in one resource. The manifest occupies another archive entry. The first 64 open files follow the previous path. Subsequent files of at most 64 KiB can be read on first open within a 4 MiB staging budget per archive. Further files fall back to a checked reopen. File and total byte limits still apply. The test authenticates a synthetic client and checks the advertised SHA-1 against the download, RPF2 layout, ordered filenames, offsets, sizes, manifest padding and exact payload. These checks run after readiness. Both builds must produce the same archive digest for each layout.

The existing `runtime_paths.py` driver uses seven alternating pairs. Its `profile128` case uses a separate script layout and records startup stages. Its restart case verifies 100 complete stop/start cycles of a child resource per trial. The native registration time includes the scheduler, runtime helpers, JSON and MessagePack.

The debug and release suites each passed 558 tests with 92 ignored by default. Formatting and Clippy passed. The Python suite passed 28 tests with eight skipped. The inventory verified 385 native hashes, four aliases and 78 RPC entries. Both local Rust builds returned the same 63 native fixture results across six completion groups. This comparison uses the pre-change Rust server as the baseline.

The additional debug run passed 23 tests each with Node 22.23.3 and 26.15.0. The file and network fixture checked all 26 expected observations twice on each runtime, including resource boundaries, binary I/O, DNS and loopback TCP, UDP, HTTP and fetch. A separate Windows check replaced the executable at one absolute path with Node 22.23.3, 26.15.0 and 24.22.1 in turn. Each version produced the expected flag digest, reused it without rewriting it and recovered from a truncated record. The unit test also covers a changed executable with identical size and modification time between cache reads. These checks cover local test fixtures. No new stock server or live multiplayer comparison was run.

To rerun the extra Node tests, set `NODE_EXECUTABLE` to each absolute executable path in turn.

```powershell
cargo test --locked --bin fxserver-rust --test server_administration --test resource_lifecycle -- --ignored --test-threads=1 node_tests:: menu_worker_refreshes_the_shared_deadline_after_polling node_resource_files_and_loopback_network_match_stock node_resource_stock_ node_resource_logs_before_startup_failure node_awaits_concurrent_exports_and_recovers_from_rejection
```

See the [README instructions](https://github.com/Opus67-User/FxServer-Rust/blob/2db8cd424684476651bed17b540946df9e441d78/README.md#lua-node-and-rpf-startup) for the release measurement commands.

## Large clothing resources on Windows

### Stream paths and standalone files

Compare 86936e0 against the revision that drops stream paths after indexing. Follow the [profile and download procedure](#archive-mappings) below with the same warm cache. Start the new build first and reverse the order for each successive pair. Sample the full profile four seconds after readiness in five alternating pairs. Each launch again advertised 74 resources and had three Node children.

| Median on Windows | 86936e0 | After indexing changes |
| --- | ---: | ---: |
| Sum of working sets | 283.75 MiB | 267.79 MiB |
| Unique resident memory | 176.66 MiB | 160.72 MiB |
| Private committed memory | 206.38 MiB | 190.40 MiB |
| Rust process working set | 130.12 MiB | 114.53 MiB |
| Ready | 1,201 ms | 1,219 ms |
| HTTP requests/s | 15,211 | 16,779 |
| HTTP p95 | 0.125 ms | 0.106 ms |

The full profile saved 15.96 MiB of summed working sets (5.6%). Median readiness was 18 ms slower. Individual startup times overlapped across builds. HTTP timings vary even when running the same executable twice. The original and revised builds both paid the cost of scanning and validating the resources.

For the empty baseline use a temporary root with an empty resources directory and a TOML file containing only `bind='127.0.0.1:0'`. For the OneSync case enable `local_game`, `local_onesync`, `local_onesync_big` and `local_onesync_extended_ids` and set `onesync_dictionary` to the same local dictionary. Sample the Rust working set 600 ms after the UDP ready line. Medians over three launches were 13.98 → 13.93 MiB empty and 14.56 → 14.54 MiB with OneSync. Only 2.28 and 2.62 MiB respectively were uniquely resident on the new build. The small differences on an empty server are within run-to-run variation.

The packed stream index now owns source paths only while preparing the filename lookup. Registered and discovered paths used for saving or migrating a cache are released after reconciliation. Large standalone streams use the same read-only snapshot as archives on both initial load and index restoration. The existing byte budget still applies. These snapshots require temporary disk space and an extra write on startup for files of at least 1 MiB. The server falls back to retaining the bytes in memory if it cannot create the mapping.

With just the ten clothing resources, the working set was 63.16 → 48.53 MiB before downloads and 103.18 → 91.87 MiB two seconds after six passes. Post-transfer USS was 50.77 → 36.41 MiB and private commit was 57.25 → 43.80 MiB (three alternating pairs). The file-backed pages touched by requests explain why the reduction in working set can shrink under load.

The six-pair download comparison matched all 12 configurations and every sampled file hash. Archive passes took 20.603 → 20.948 ms and stream passes took 16.407 → 19.997 ms. Per-process stream medians ranged from 11.541 to 24.906 ms on the baseline and 13.325 to 28.941 ms on the candidate. To reduce the time between comparisons, keep both builds running on separate loopback ports. Alternate which build goes first on every pass and reverse launch order for each of four process pairs. Compare the same configurations, time two warmups and 60 measured passes per group per pair, and verify every SHA-1 outside the timed interval. The pooled medians across 240 passes per build were 21.385 → 21.135 ms for archives, 16.676 → 15.848 ms for the 30 sampled streams and 4.500 → 4.558 ms for all four streams of the small standalone clothing resource (9 MiB total). Both transfer trials used a warm filesystem cache. Neither measures real players or cold disk access.

The independent paired synthetic benchmark matched all 13 Lua checksums. Named and hashed native batches took 0.530 → 0.579 ms and 0.672 → 0.662 ms. KVP mutation took 8.297 → 8.389 ms, simulation 0.823 → 0.799 ms and file operations 115.737 → 113.474 ms. Eight keep-alive workers delivered 12,982 → 15,692 requests/s at p95 1.196 → 1.040 ms. Single-client fresh connections measured 107 → 118 requests/s at p95 15.982 → 16.001 ms. At 32 workers throughput fell from 16,012 to 15,867 requests/s on keep-alive and from 7,575 to 7,345 on fresh TCP. A same-binary control on the original release also varied (18,442 vs 16,161 requests/s at eight keep-alive workers). These trials do not establish a general speedup or rule out slower workloads.

### Archive mappings

Compare release build bb58644 with the revision introducing file-backed archives. Use a disposable loopback copy of the same ESX installation, including the original manifests and asset bytes. The local dataset is private. Exact reproduction requires those assets. The ten clothing resources contained 50,416 source files totaling 18,657,123,198 bytes. They advertised 50,335 stream entries. A separate local MariaDB 13.1 instance was populated from resource schemas. No production database, dashboard, registration key, player or external traffic was involved.

Use the [ESX setup](esx-startup.md#reproduction) with Node 26.14.0, OneSync on, six slots, system chat and the local ESX core, standalone, addon and clothing groups. Start chat, oxmysql, esx_lib and es_extended first, then the four groups in that order. The status route reported 74 resources. Build the stream packs and allow migrations to finish before timing. The initial baseline pack build took about 128 seconds and is excluded from all warm results. Both runs can log canceled Lua threads at shutdown. These messages occurred after the quit command.

Measure five alternating pairs with fresh server processes using the same warmed disk cache and disposable schema. Time launch to the UDP ready line. Four seconds later sample the parent and its three Node children with psutil on Windows. Sum working sets, unique resident bytes and private committed bytes separately. Check /info.json and time 500 sequential /dynamic.json requests on one warm HTTP connection, checking that clients stays zero. Report medians of per-launch values. The sums exclude MariaDB. Working sets can double-count shared pages. The separate USS measure excludes shared resident pages.

| Warm ESX profile | bb58644 | Reused mappings |
| --- | ---: | ---: |
| Sum of working sets | 362.96 MiB | 284.41 MiB |
| Unique resident memory | 255.89 MiB | 177.40 MiB |
| Private committed bytes | 285.81 MiB | 206.42 MiB |
| Rust process working set | 207.98 MiB | 130.34 MiB |
| Ready | 1,298 ms | 1,197 ms |
| HTTP requests/s | 14,345 | 15,427 |
| HTTP p95 | 0.184 ms | 0.116 ms |

An unsigned synthetic initConnect request did not receive an admission token on the full profile. The post-transfer measurement therefore used the ten clothing resources alone. Three alternating pairs sampled the Rust process before the configuration request and two seconds after six passes of the same downloads. Working sets rose from 106.28 to 108.18 MiB on the baseline and from 63.12 to 103.36 MiB on the candidate. Post-transfer USS was 94.21 vs 50.96 MiB, and private commit was 102.27 vs 57.95 MiB. A process monitor that includes file-backed pages can show a much smaller reduction after players download assets. Paging under system memory pressure, cold storage latency and live player traffic were not tested.

For the transfer comparison, start just the ten clothing resources in the same directory on a loopback port. Use the initConnect and getConfiguration requests from [the stream benchmark](../tools/benchmarks/stream_pack_benchmark.py). Compare resource descriptions sorted by JSON key, then fetch all ten resource.rpf files (40,755,200 bytes) and the first three stream names per resource in sorted order (18,218,669 bytes in total). Verify each response against its advertised SHA-1 outside the timed interval. Run one warmup and 15 timed passes per group in six alternating pairs. All 12 configurations matched. The medians of the per-launch transfer medians were 25.509 → 25.266 ms for archives and 23.764 → 20.625 ms for streams. Small timing changes are within run-to-run variation.

The server stores archives of at least 1 MiB in an anonymous temporary file and maps it read-only once. The sole writable handle belongs to the constructor. The file is never reopened, resized or written after mapping. Bytes owns the mapping, so outstanding transfers retain an immutable snapshot across resource stop and restart. Mapping or temporary storage failure falls back to the existing heap buffer. The original size limit still applies. Pages accessed by downloads may become resident, and the OS can reclaim clean file-backed pages. Temporary storage and the filesystem cache still cost space. The change does not reduce the bytes sent to players.

Stream packs share relative paths and transfer entries directly into the filename index when there are no registered streams or saved index to reconcile. The first path in sorted order still wins for duplicate names. A first experiment using chunked file reads and a second mapping each download separately both reduced idle memory but slowed archive delivery in longer runs. The selected implementation reuses the same view across requests.

The paired Lua and HTTP control used the same release builds with the standard synthetic fixtures. All 13 Lua checksums matched. Eight keep-alive workers measured 16,601 → 16,874 requests/s with p95 0.963 → 0.981 ms. Single-worker fresh TCP measured 185 → 176 requests/s with p95 15.972 → 15.863 ms. Named and hashed native batches took 0.535 → 0.533 and 0.677 → 0.674 ms. KVP mutation slowed from 8.400 to 8.678 ms and simulation from 0.841 to 0.848 ms. These independent controls do not establish that the package changes affected unrelated runtime paths.

## Script memory after startup

The Windows release comparison used the parent revision 8c7e9ec and the change introducing [node_memory.py](../tools/benchmarks/node_memory.py). Five pairs alternated launch order. Each fresh loopback server started five separate Node 26.14.0 workers and 80 Lua resources. Two workers loaded a table of 120,000 strings each. Each Lua script created 2,000 temporary strings. Two seconds after the UDP readiness line, the benchmark sampled the Rust process and all five workers using psutil 7.2.2. It checked the table tails during startup and exercised commands in every worker and the last Lua resource after sampling.

| Median | Before | After |
| --- | ---: | ---: |
| Sum of working sets | 334.89 MiB | 250.19 MiB |
| Unique resident memory (USS) | 190.21 MiB | 127.85 MiB |
| Rust USS | 70.11 MiB | 51.01 MiB |
| Node USS combined | 119.91 MiB | 77.09 MiB |
| Private committed bytes | 236.88 MiB | 170.53 MiB |
| Time to UDP readiness | 865.34 ms | 746.98 ms |

Working-set sums count shared pages more than once. USS counts only resident pages private to each process. Private commit also includes memory that may be paged out. Each row is a separate median. This is a startup snapshot with generated resources and no txAdmin, connected players or database. It cannot predict peak memory or steady-state usage under player load. Scripts that use web APIs immediately will still pay their initialization cost.

A separate Windows loopback check started the original loadscreen 2.2.1 and screencapture 0.18.1 resources with OneSync enabled, the server dictionary and a small Lua probe checking the screenshot-basic alias. Three alternating pairs sampled the Rust process and two Node workers two seconds after launch. Median working-set sums fell from 132.93 to 117.91 MiB and USS from 61.38 to 50.98 MiB. All six launches reported the started capture resource and a callable alias. This sample covered idle memory while other test suites ran, with no transfer in progress.

Ordinary workers defer web globals, skip unused fallback modules, release startup inputs and collect garbage once before starting events. Each Lua VM with a running collector collects after its startup scripts. The resource VM isolation and heap limits remain in place.

The independent [paired benchmark](../tools/benchmarks/rust_pair_benchmark.py) measured these medians with no Node workload. It used seven alternating rounds per HTTP case. All Lua workload checksums matched. A prior control comparing two copies of 8c7e9ec also showed substantial variation, including 154 vs 122 requests/s on single-client fresh TCP. The following differences do not establish a causal change in networking speed.

| HTTP mode and workers | Requests/s before | After | p95 ms before | After |
| --- | ---: | ---: | ---: | ---: |
| keep_alive/1 | 7178 | 7020 | 0.206 | 0.090 |
| keep_alive/8 | 14575 | 16378 | 0.878 | 0.873 |
| keep_alive/32 | 15824 | 15879 | 4.305 | 4.202 |
| new_tcp/1 | 182 | 138 | 15.828 | 16.001 |
| new_tcp/8 | 3463 | 6369 | 1.793 | 1.553 |
| new_tcp/32 | 5122 | 5554 | 7.818 | 7.849 |

| Lua batch | Before (ms) | After (ms) |
| --- | ---: | ---: |
| arithmetic | 0.036 | 0.030 |
| hash | 1.627 | 1.690 |
| convar | 4.767 | 4.945 |
| state | 1.551 | 1.524 |
| simulation | 0.789 | 0.854 |
| named | 0.546 | 0.577 |
| hashed | 0.647 | 0.666 |
| registry | 17.296 | 16.615 |
| kvp | 2.834 | 2.706 |
| kvpmutation | 8.441 | 8.431 |
| kvpscan | 2.153 | 2.106 |
| files | 108.966 | 110.939 |
| password | 270.048 | 271.110 |

## Active OneSync players

The Linux release probe launches the server on a random loopback port with OneSync big mode, extended IDs, default rate limits and one small Lua resource. Each ENet peer sends 20 unreliable position updates, two reliable Lua round trips and one reliable damage event per second. It also acknowledges replication. Groups are roughly a kilometre apart. The initial spawn adds eight player entities every 60 ms while servicing the other peers. After three seconds of warm-up the driver measures active traffic, then drains replies for two seconds.

Run on Linux with the dictionary prepared by [setup-server.ps1](../tools/setup-server.ps1). Allow more file descriptors than players. Use even player counts and group sizes.

```sh
export FX_ONESYNC_DICTIONARY="$PWD/server-data/onesync-dictionary.bin"
LOAD_PLAYERS=1000 LOAD_GROUP=16 LOAD_SECONDS=60 cargo test --release --locked --test server_administration active_onesync_load -- --ignored --nocapture
```

The test checks the final connection count, changing coordinates for every player, script reply order, damage sender and sequence, replicated updates and at least 99 movement ACK packets per 100 movement sends. The ACK ratio is a proxy. UDP drops count all datagrams discarded at the server socket, including protocol traffic, from startup. The p95 and p99 columns give Lua round-trip times in milliseconds. CPU uses Linux process ticks at 100 Hz and 100% means one logical CPU. RSS assumes 4 KiB pages.

The driver and server shared a four-CPU Linux quota on an AMD EPYC 9V45 with 16 GiB RAM. The system UDP receive buffer default was 212,992 bytes and the maximum request was 4 MiB. On the original release (`93663c9`, server code identical to `def4e07`), a 500-player repeat disconnected after 1.50 seconds with 78,739 socket drops. At 1,000 players the original staged trial lost a peer during setup. In a separate fast-spawn run the first disconnect came 2.05 seconds into traffic, with 30 of 4,103 replies received at cutoff.

The server builds a spatial index once per large replication tick. Known and owned objects, population sectors and custom radii still go through scope checks. A per-tick cache shares encoded updates only for identical node masks. Movement-only batches skip the all-player creation check. The transport requests receive buffer space based on capacity, drains bounded batches of events and routes damage to the addressed peers.

| Players | Group | Seconds | Movement ACKs / sends | Script replies / sends | Damage forwards / sends | p95 | p99 | Socket drops | CPU |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 256 | 64 | 15 | 76,800 / 76,800 | 7,680 / 7,680 | 3,840 / 3,840 | 22.2 | 68.5 | 0 | 41.3% |
| 500 | 16 | 15 | 150,000 / 150,000 | 15,000 / 15,000 | 7,500 / 7,500 | 5.0 | 11.1 | 0 | 37.5% |
| 1,000 | 16 | 60 | 1,200,000 / 1,200,000 | 120,000 / 120,000 | 60,000 / 60,000 | 11.9 | 22.7 | 0 | 67.7% |

A second 1,000-player run with `FAST_SPAWN=1 LOAD_SECONDS=15` paused 2 ms per eight entities during spawn. All 300,000 movement ACKs, 30,000 replies and 15,000 damage events arrived with no disconnects or socket drops. Script p95/p99 was 17.3/56.2 ms.

The original 256-player dense run missed 65 script replies and 31 damage forwards. Its successful replies had lower p95 latency (13.9 ms). In the new dense run the driver fell up to 250 ms behind schedule and caught up. An intermediate build with a fixed 64-datagram budget held 1,000 players for 60 seconds with 1,196,610 ACKs, 14,065 socket drops and all 180,000 reliable events delivered. Its script p95/p99 was 28.1/123.5 ms. The final transport can process up to 256 datagrams per pass. These synthetic tests exclude client rendering, real combat simulation, voice, NPCs, production scripts, database traffic and WAN latency.

The separate Lua and HTTP control used `tools/benchmarks/rust_pair_benchmark.py` with Python's Windows-only `subprocess.CREATE_NO_WINDOW` set to 0 on Linux. All 13 Lua checksums matched. Median named and hashed Lua native batches took 0.447 → 0.493 ms and 0.507 → 0.532 ms. Eight-worker keep-alive throughput was 14,417 → 14,273 requests/s (p95 1.185 → 1.248 ms) and fresh TCP was 8,160 → 8,322 (p95 1.700 → 1.683 ms). Single-worker keep-alive fell from 33,452 to 26,118 requests/s. Reversing the launch order gave 0.446 → 0.421 ms for named calls and 0.504 → 0.509 ms for hashes. Eight-worker keep-alive was 17,665 → 17,508 requests/s (p95 1.006 → 0.965 ms), fresh TCP was 8,371 → 8,383 (p95 1.769 → 1.540 ms) and single-worker keep-alive rose from 19,528 to 25,476 requests/s. The single-worker result varied with run order.

In two isolated runs per version, all 12 checksums from the release `p2_profile` probes matched. The 96-player scope tick medians were 242 and 253 µs before, 256 and 280 µs after. This smaller case uses a full scan on both versions.

## Stream downloads during gameplay

The Linux `active_onesync_streaming` test adds authenticated HTTP downloads to the [active OneSync workload](#active-onesync-players). Each connected player uses its own session token for `getConfiguration`, the generated `resource.rpf` and eight stream files. The driver checks HTTP status and hashes each response as it arrives. Archive SHA-1 must match the configuration. The stream names, sizes and SHA-1 values must agree with the source files and configuration. Every download must finish during the active traffic window.

The default fixture contains 8 MiB of deterministic synthetic data per player. Four files use clothing drawable and texture names, two represent a vehicle model and texture, and two represent a prop and a map. The RSC7 headers exercise metadata handling. These bytes test file delivery only. A FiveM client is still needed to check mounting, texture loading and rendering.

```sh
export FX_ONESYNC_DICTIONARY="$PWD/server-data/onesync-dictionary.bin"
LOAD_PLAYERS=1000 LOAD_GROUP=16 LOAD_SECONDS=60 LOAD_WORKERS=16 cargo test --release --locked --test server_administration active_onesync_streaming -- --ignored --nocapture
LOAD_PLAYERS=1000 LOAD_GROUP=16 LOAD_SECONDS=30 LOAD_WORKERS=32 LOAD_BURST=1 cargo test --release --locked --test server_administration active_onesync_streaming -- --ignored --nocapture
```

By default, the driver schedules one pack per player across the first 90% of the run. Setting `LOAD_BURST=1` starts the workers together and removes the delay between packs. Each worker handles one player at a time and downloads files sequentially. `LOAD_WORKERS` accepts 1–64. To replace the generated files, set `FX_LOAD_STREAM_DIR` to a flat directory of your own assets with lowercase extensions `.ydd`, `.ytd`, `.yft`, `.ydr`, `.ymap`, `.ytyp`, `.ybn` or `.ycd`. The driver copies regular files into a temporary resource. Start small since every peer downloads the entire directory.

The following trials used 1,000 active peers in groups of 16 on the same four-CPU Linux environment. Each download trial verified 9,000 files totaling 8,396,800,000 bytes. Configuration requests are excluded from that count. Throughput divides file bytes by time from gameplay start to the last completed pack, including scheduled pauses. Pack latency includes configuration, downloads and SHA-1 checks. Lua percentiles cover the whole gameplay window.

| Trial | Last pack (s) | MB/s | Pack p95 (ms) | Lua p95 / p99 (ms) | Movement ACKs | UDP drops | Server CPU |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Gameplay only, 60 s | — | — | — | 16.4 / 56.5 | 99.99% | 742 | 72.4% |
| Paced, 60 s | 53.952 | 155.63 | 18.69 | 16.9 / 125.3 | 99.56% | 23,565 | 75.8% |
| 32 workers, 30 s | 2.036 | 4124.34 | 86.34 | 1037.7 / 2141.7 | 93.36% | 77,760 | 76.4% |
| 32 rate-limited workers, 60 s | 31.759 | 264.39 | 1025.37 | 71.5 / 161.1 | 99.64% | 23,633 | 83.5% |

Every player stayed connected and received all expected Lua replies and damage events in these four trials. The unlimited burst **failed** the 99% movement ACK threshold. During its first second, the download and gameplay driver used about 3.09 CPU cores while the server used 1.01. The shared CPU quota and local file hashing limit what this test can establish about server capacity. These are individual runs. The no-download control also recorded drops.

For the rate-limited trial, add `LOAD_BYTES_PER_SEC=8388608` and set `LOAD_SECONDS=60` in the burst command. The speed cap is per download worker. It applies only to the client test driver and leaves server settings unchanged.

### UDP isolation during download bursts

The server runs the ENet sockets and their I/O driver on a dedicated thread so that HTTP work cannot queue ahead of gameplay on the same runtime worker. HTTP session lookup uses the existing unique token hash as an index and still checks the exact token, address and drop state. No bandwidth cap or change to the 99% ACK threshold was applied.

The repeat used the same Linux AMD EPYC 9V45 host with a four-CPU quota. An initial attempt to put the entire driver on two CPUs delayed gameplay sends by up to 1.66 seconds during file hashing. At 2.13 seconds it had sent just 13,000 movements. For the controlled comparison the server inherited CPUs 2 and 3, the gameplay driver used CPU 0 and all 32 download workers shared CPU 1. The unpinned runs shared the host's scheduling and CPU quota. Each run used 1,000 peers in groups of 16 for 30 seconds.

| Server | CPU placement | Movement ACKs / 600,000 | Socket drops | Lua p95 / p99 ms | Last pack s | MB/s |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| a023c24 | Separate | 599,336 | 3,753 | 48.0 / 88.7 | 6.169 | 1,361.17 |
| a023c24 | Separate | 597,049 | 10,684 | 38.6 / 170.9 | 6.213 | 1,351.54 |
| Updated | Separate | 600,000 | 0 | 29.1 / 150.1 | 6.104 | 1,375.59 |
| Updated | Separate | 600,000 | 0 | 15.4 / 35.0 | 6.035 | 1,391.30 |
| Original burst above | Shared | 560,184 | 77,760 | 1,037.7 / 2,141.7 | 2.036 | 4,124.34 |
| Updated | Shared | 598,075 | 4,246 | 165.7 / 320.2 | 2.237 | 3,752.85 |
| Updated | Shared | 600,000 | 0 | 74.7 / 169.7 | 2.135 | 3,932.99 |

Each run checked all 9,000 files, 60,000 ordered Lua replies and 30,000 damage forwards. The server and the driver still use the same physical host. Unpinned transfer throughput was 5–9% lower than in the original burst. These are individual runs and scheduling varied. The first isolated run also had a higher Lua p99 than the first baseline.

To reproduce the separate CPU budgets on Linux, select four CPU IDs available to the process. Use the dictionary export above. The server inherits the requested affinity before the test moves its own threads. Omit both CPU variables and the `taskset` prefix to repeat with shared scheduling.

```sh
LOAD_GAME_CPUS=0 LOAD_HTTP_CPUS=1 LOAD_PLAYERS=1000 LOAD_SECONDS=30 LOAD_WORKERS=32 LOAD_BURST=1 \
  taskset -c 2,3 cargo test --release --locked --test server_administration active_onesync_streaming -- --ignored --nocapture
```

For the separate Lua and HTTP control, run `tools/benchmarks/rust_pair_benchmark.py` on the two release binaries in both launch orders. On Linux set `subprocess.CREATE_NO_WINDOW = 0` before calling its `main()`. All 13 Lua checksums matched in both comparisons. The following medians always show a023c24 → updated. HTTP results use eight workers. Lua batches used 500 iterations for named and hashed natives and 5,000 for the registry probe.

| Control | Original launched first | Updated launched first |
| --- | ---: | ---: |
| Named native batch, ms | 0.436 → 0.473 | 0.433 → 0.404 |
| Hashed native batch, ms | 0.511 → 0.534 | 0.508 → 0.476 |
| Resource registry, ms | 10.404 → 12.417 | 10.285 → 11.729 |
| HTTP keep-alive, requests/s | 17,114 → 18,164 | 17,138 → 16,978 |
| HTTP keep-alive p95, ms | 0.926 → 0.945 | 0.970 → 0.983 |
| Fresh TCP, requests/s | 8,555 → 8,604 | 7,518 → 7,951 |
| Fresh TCP p95, ms | 1.490 → 1.521 | 1.787 → 1.764 |

The resource registry probe was 14–19% slower in both orders. Single-worker fresh TCP throughput also decreased (15,359 → 14,716 and 16,189 → 15,894 requests/s). Named and hashed native timings and keep-alive throughput changed direction with launch order.

### Windows repeat with shared CPUs

The [December 17 Windows runs](observations/2026-12-17/windows-udp-bursts.json) tested the parent `a023c24b` and the UDP isolation and session index change `417e242d` using the same Rust 1.100.1 release compiler and locked dependencies from each revision. The driver came from the current checkout. The driver, 32 download workers and server shared all 12 logical CPUs of a Ryzen 5 5500 without affinity settings. This repeats the workload from the Linux comparison above on a different OS and CPU. All rows used synthetic ENet peers on loopback and the same OneSync dictionary.

Each 30-second burst used 1,000 peers in groups of 16. The original 99% movement ACK threshold, per-peer movement and sequence checks, ordered Lua replies, damage forwards, active transfer window, exact file lengths and SHA-1 checks were left enabled. The rows below follow execution order. Each run checked 9,000 files totaling 8,396,800,000 bytes. Counts include the driver's two-second drain.

| Release | Movement ACKs / 600,000 | Lua replies / 60,000 | Damage / 30,000 | Lua p95 ms | Last pack s | MB/s | Result |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| `a023c24b` | 125,468 | 20,605 | 12,856 | 19,398.8 | 1.627 | 5,161.03 | Failed |
| `417e242d` | 600,000 | 60,000 | 30,000 | 232.0 | 2.230 | 3,765.19 | Passed |
| `417e242d` | 600,000 | 60,000 | 30,000 | 99.4 | 1.951 | 4,303.48 | Passed |
| `a023c24b` | 140,372 | 26,550 | 15,593 | 17,893.5 | 1.988 | 4,224.15 | Failed |
| `04d16762` | 600,000 | 60,000 | 30,000 | 113.1 | 2.041 | 4,114.17 | Passed |
| `04d16762` | 600,000 | 60,000 | 30,000 | 91.7 | 1.570 | 5,347.26 | Passed |

The isolated version transferred 27.0% fewer bytes per second in the first order and 1.9% more in the reverse order. Both parent runs failed the per-peer completion check and were well below the ACK threshold. At about four seconds the parent had acknowledged 22,379 of 80,000 movements and 22,606 of 71,000. The isolated version had acknowledged 79,475 and 79,190 of 80,000. Among those four trials the fastest download coincided with the fewest ACKs. These results give no consistent transfer penalty for isolation on this host.

The driver itself lagged its schedule by up to 1.60 s in the historical pairs. The ACK counts use the original unnumbered movement workload. The Windows host UDP error counter did not increase in either pair. It cannot measure drops on one socket or distinguish queued work from lost traffic. Latencies cover received replies only, so the two incomplete rows omit many requests.

The two final rows used the embedded game host from the measured `04d16762` package without the dashboard. Each completed all ordered replies and damage events with zero sequence gaps. Several server changes separate this build from `417e242d`, so these rows only check current behavior.

#### Download concurrency control

We repeated the two historical launch orders with eight download workers and the same 1,000 peers, file volume, duration and checks. Only the driver's worker count changed.

| Release | Movement ACKs / 600,000 | Lua replies / 60,000 | Damage / 30,000 | Max driver delay ms | Lua p95 ms | MB/s | Result |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| `a023c24b` | 127,723 | 21,286 | 13,409 | 33 | 20,120.9 | 4,737.50 | Failed |
| `417e242d` | 600,000 | 60,000 | 30,000 | 55 | 69.3 | 3,695.67 | Passed |
| `417e242d` | 600,000 | 60,000 | 30,000 | 42 | 59.5 | 4,574.86 | Passed |
| `a023c24b` | 133,345 | 23,766 | 14,603 | 34 | 19,291.2 | 4,441.11 | Failed |

At eight workers the largest send delay fell to 55 ms across all four runs. The parent still failed both gameplay checks. The transfer difference again changed sign, from −22.0% with the parent first to +3.0% with the isolated version first. Both versions verified all 9,000 files in every run. With only two observations per setting, the results support keeping the UDP isolation and give no basis for a production bandwidth cap.

### Separating registry calls from Lua path matching

The original registry probe mixes six server operations with a Lua pattern that extracts the last path component. The pair driver now uses equal-length directory names independent of executable names and the isolated probes use equal-length roots too. The new `registry_path_equal` case reads the path on every iteration and compares it with a saved value. The existing `registry_cached_path` case runs the pattern on that saved value without a native call in the loop.

[Four alternating pairs](observations/2026-12-17/windows-registry.json) followed an unmeasured pair. Each launch checked eight batch checksums and reported the median of the final seven times using the millisecond game timer. The table shows medians of the four reported values. For the long-path repeat, run the first four cases again with Python's temporary directory under a new `TemporaryDirectory()` and a child named with 32 copies of `x`. This added 45 characters to the path.

| Batch, ms | Parent | Isolated | Parent, longer path | Isolated, longer path |
| --- | ---: | ---: | ---: | ---: |
| 5,000 combined operations | 22 | 23 | 47 | 49 |
| 25,000 path reads and Lua matches | 82 | 85 | 207.5 | 218.5 |
| 25,000 Lua matches on a saved path | 70 | 73 | 194 | 204 |
| 25,000 path reads with equality | 12 | 12 | 13 | 13 |

On the short path, the entire 3 ms difference also appeared when only Lua pattern matching ran. On the long path, that control accounted for 10 ms of an 11 ms difference. The metadata count batch rose from 8 to 9 ms. Metadata reads stayed at 12 ms, resource count at 2 ms and the invalid index probe at 5 ms. The game name batch went from 1.5 to 1 ms. The combined workload is sensitive to path length even with identical native timings. The results do not isolate the cause of the earlier Linux difference and do not justify a server-side registry change.

The [full Lua and HTTP control](observations/2026-12-17/windows-udp-controls.json) matched all 13 checksums. Registry times rose from 19.797 to 20.471 ms with the parent first and 19.922 to 20.821 ms in reverse order. Those changes of 3.4% and 4.5% are smaller than the earlier Linux observation. Pooled medians of 500 named and hashed calls rose from 0.769 to 0.780 ms and 0.901 to 0.922 ms. Eight keep-alive workers measured 7,428 → 7,458 requests/s with p95 of 2.005 → 2.014 ms. Fresh TCP at eight workers measured 4,307 → 4,304 requests/s with p95 of 2.624 → 2.605 ms. Keep-alive throughput fell with one worker (5,202 → 4,924) and 32 workers (7,070 → 6,894).

#### Reproducing the Windows comparisons

Build each historical revision in a separate archive directory with `cargo build --release --locked --bin fxserver-rust`. Name the executables after the short revisions. Run the following in a PowerShell session with `FX_ONESYNC_DICTIONARY` pointing to the same dictionary. Use the same release test executable across trials, without other builds or benchmarks running concurrently. For the current package, repeat the 32-worker command twice with `LOAD_EXECUTABLE` set to the absolute path of `package\escrow-host.exe`. Set `LOAD_WORKERS` to 8 and repeat the historical sequence for the concurrency control.

```powershell
$env:LOAD_PLAYERS = '1000'
$env:LOAD_GROUP = '16'
$env:LOAD_SECONDS = '30'
$env:LOAD_BURST = '1'
$env:LOAD_DOWNLOAD_ROUNDS = '1'
$env:LOAD_WORKERS = '32'
foreach ($name in 'a023c24b','417e242d','417e242d','a023c24b') {
    $env:LOAD_EXECUTABLE = (Resolve-Path ".\$name.exe").Path
    cargo test --release --locked --test server_administration active_onesync_streaming -- --ignored --nocapture
}
$a = '.\a023c24b.exe'
$b = '.\417e242d.exe'
python -B tools/benchmarks/rust_pair_benchmark.py ab.json $a $b
python -B tools/benchmarks/rust_pair_benchmark.py ba.json $b $a
python -B tools/benchmarks/resource_performance.py registry.json $a $b --rounds 4 --cases registry_combined registry_path registry_cached_path registry_path_equal registry_metadata_count registry_metadata registry_game registry_count registry_index
```

### Simulated network conditions

Set `LOAD_WAN=1` for a reproducible mix of network conditions. The profile is an assumption for testing, independent of any actual player telemetry.

| Share | Base RTT | Jitter per direction | HTTP cap per worker |
| ---: | ---: | ---: | ---: |
| 20% | 24 ms | ±2 ms | 32 MiB/s |
| 40% | 46 ms | ±4 ms | 16 MiB/s |
| 30% | 76 ms | ±6 ms | 8 MiB/s |
| 10% | 124 ms | ±10 ms | 4 MiB/s |

After all peers connect, the driver delays UDP datagrams in both directions below ENet, including acknowledgements. Each direction has its own queue and deterministic pseudo-random jitter. The queues preserve order. During active traffic and reply collection the driver also discards approximately 0.05% of datagrams per direction before delivery. This count is separate from server socket drops. The driver samples each client's smoothed ENet RTT once per second. Lua timings include application processing and reliable retransmissions.

HTTP uses a timing model. The driver adds one base RTT for connection setup and one per configuration or file request, then applies the profile's receive limit with libcurl. Set `LOAD_BYTES_PER_SEC` to override the rate per worker. The model omits TCP packet loss, congestion between users, and WAN delay during initial login. The driver and server still share one host.

```sh
LOAD_WAN=1 LOAD_BURST=1 LOAD_WORKERS=32 LOAD_PLAYERS=1000 LOAD_SECONDS=60 cargo test --release --locked --test server_administration active_onesync_streaming -- --ignored --nocapture
```

One 60-second run with 32 workers completed 9,000 verified downloads (8,396,800,000 bytes) in 45.981 s. The pack p95 was 3.347 s. All 1,000 players moved and stayed connected. After the two-second drain the driver counted 1,198,828 movement ACKs for 1,200,000 sends (99.90%), 120,000 ordered Lua replies and 60,000 ordered damage forwards. Lua p50/p95/p99 was 57.3/136.8/149.7 ms. The driver deliberately discarded 4,530 UDP datagrams. The server socket recorded zero drops. Server CPU averaged 90% of one logical CPU. The largest send scheduling delay was 59 ms.

| Base RTT | ENet samples | Measured p50 | p95 | p99 |
| ---: | ---: | ---: | ---: | ---: |
| 24 ms | 12,000 | 32 ms | 39 ms | 45 ms |
| 46 ms | 24,000 | 54 ms | 60 ms | 66 ms |
| 76 ms | 18,000 | 84 ms | 90 ms | 95 ms |
| 124 ms | 6,000 | 132 ms | 139 ms | 143 ms |

With the dedicated UDP thread and separate CPU budgets above, a 60-second repeat with `LOAD_WAN=1` kept all 1,000 players moving. The 9,000 files finished in 45.744 s (pack p95 3.341 s). The driver dropped 4,514 datagrams by design. The server socket dropped zero. The test received 1,198,804 of 1,200,000 movement ACKs (99.90%), 120,000 ordered Lua replies and 60,000 ordered damage forwards after the drain. Lua p50/p95/p99 was 56.5/136.1/147.2 ms. Server CPU averaged 86.6% of one logical CPU. Maximum send delay was 61 ms.

| Base RTT | ENet samples | Measured p50 | p95 | p99 |
| ---: | ---: | ---: | ---: | ---: |
| 24 ms | 11,800 | 31 ms | 36 ms | 40 ms |
| 46 ms | 23,600 | 53 ms | 58 ms | 61 ms |
| 76 ms | 17,700 | 83 ms | 88 ms | 91 ms |
| 124 ms | 5,900 | 132 ms | 137 ms | 141 ms |

## Large streaming resources

Windows 11 x64, i7-13700H, 20 logical processors, 32 GiB RAM. Release builds used the same local resource trees. Each trial started a separate process, checked `/info.json`, checked the advertised stream names and sizes, shut down and repeated against the same directory. Cold means a new server cache. The OS file cache was left alone. Times include process startup through the first active resource list. They exclude player connection, download and game rendering.

| Stream files | Cache | Control seconds, in trial order | Updated seconds, in trial order | Median change |
| ---: | --- | --- | --- | ---: |
| 1,453 | New | 0.362, 0.329, 0.331 | 1.085, 0.143, 0.139 | −57% |
| 1,453 | Reused | 0.060, 0.061, 0.060 | 0.059, 0.046, 0.044 | −24% |
| 26,296 | New | 5.848, 5.864, 5.227 | 4.219, 13.089, 3.845 | −28% |
| 26,296 | Reused | 0.610, 0.387, 0.361 | 0.360, 0.264, 0.278 | −28% |

The small control was `9ff262f41`. It rejected the 8,835,112,554-byte resource at 16,384 files. The large control used the same code with only four limits raised to match the updated build. Set `MAX_STREAM_FILES` to 65,536, `MAX_PACK_BYTES` to 32 GiB, `MAX_INDEX_BYTES` to 32 MiB and `MAX_TABLE_BYTES` to 16 MiB. Keep the four-worker scheduling unchanged for that control.

The updated build prepares independent packs concurrently at 256 MiB or more with at least 16 files. It uses up to 16 workers, one per nonempty group at most, bounded by available parallelism. Each uses 512 KiB read and write buffers. New packs without script-registered assets can use the embedded file table alone. Existing indexes and registered assets retain the separate metadata path.

The updated build won two of three cold trials for each size. Its worst cold result was slower for both sizes. All 1,453 downloads (566,743,013 bytes) matched the source and advertised SHA-1 in both builds. Cumulative request time rose from 0.571 to 0.707 s in that single verification pass. A separate updated-build run verified all 26,296 downloads in 8.297 s of cumulative request time. These transfer times exclude hashing and source reads.

The final Python control launched the updated build first. All 13 Lua checksums matched. Median times for 500 iterations over nine samples were 0.602 → 0.556 ms for named calls and 0.689 → 0.665 ms for hashed calls. Over seven trials at eight workers, keep-alive throughput was 18,069 → 18,120 requests/s with p95 0.771 → 0.793 ms. Fresh TCP fell from 5,946 to 4,164 requests/s with p95 1.274 → 1.395 ms. Individual fresh TCP trials ranged from 2,050 to 9,071 requests/s for the control and 2,572 to 8,794 for the updated build.

The native fresh TCP driver timed out on connect at its default workload. A smaller run with eight workers and 32 requests each completed six rounds per build. All response digests matched. Throughput was 35,499 → 36,099 requests/s with p95 277 → 278 µs. The two clients show no consistent HTTP speedup. Separately, a disposable txAdmin profile running the packaged Windows EXE started the large resource alongside the monitor, listed it in `/info.json` and answered a UDP discovery request. No in-game clothing rendering was tested.

Build each revision with `cargo build --release --locked --bin fxserver-rust` and save separate executables. Use a resource root containing the two clothing packs or equivalent local assets. The packs are not redistributed. The two timed stream comparisons alternate launch order and use three trials per build.

```powershell
python -B tools/benchmarks/stream_pack_benchmark.py $root small.json before.exe after.exe --resources $small --trials 3 --verify
python -B tools/benchmarks/stream_pack_benchmark.py $root large.json limits.exe after.exe --resources $large --trials 3
python -B tools/benchmarks/stream_pack_benchmark.py $root verified.json after.exe --resources $large --trials 1 --verify
python -B tools/benchmarks/rust_pair_benchmark.py controls.json after.exe before.exe
python -B tools/benchmarks/tcp_phases.py tcp.json before.exe after.exe --rounds 6 --count 32
```

## Windows single-file size

On Windows x64 with Rust 1.100.1 MSVC and the same 38781 bridge, the top-level `FXServer.exe` shrank from 34,325,504 bytes at `b5242120c` to 23,107,072 bytes (−32.7%). The shared-CRT game host still occupies 16,317,952 bytes on disk once installed. The launcher embeds it as a 6,437,178-byte zlib stream. The third-party notices take 41,947 bytes compressed.

The launcher checks the installed host against the build-time SHA-256 digest. A missing or stale host triggers bounded decompression and verification before atomic replacement. Standalone play skips host extraction. The first install still downloads external components.

To reproduce, [build the bridge](svadhesive.md) once and run `cargo xtask package` with a fresh destination on each revision. Measure the top-level EXE with `(Get-Item .\FXServer.exe).Length`. From the repository root, set `$package` to the new absolute destination and run the following in a fresh PowerShell session with `CFX_ESCROW_BRIDGE` set.

```powershell
python -B tools/verification/check_escrow_bootstrap.py "$package/FXServer.exe"
$env:FXSERVER_BUNDLE = "$package/package"
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = '-C target-feature=+crt-static'
cargo test --locked --release --bin fxserver-rust --target x86_64-pc-windows-msvc portable::
```

In a new writable directory, launch a copy of the top-level EXE with `+set txAdminPort PORT` on an available port. Check the loopback dashboard and compare `txRuntime/FXServer.exe` and `THIRD-PARTY.txt` byte for byte with `package/escrow-host.exe` and `package/THIRD-PARTY.txt`. The Escrow probe checks first launch, stale host repair and worker readiness without a registration key.

## Fresh TCP connections

Windows 11 x64, i7-13700H, release builds [b534de9a](https://github.com/Pandatean/FxServer-Rust/commit/b534de9a377cf1371e751422864c24bb2c00baae) → [564cc29d](https://github.com/Pandatean/FxServer-Rust/commit/564cc29df9b69594d010103a1a9928a1cc0781fb). [Raw samples](observations/2026-12-14/tcp.json).

Three tasks per listener take turns handling new sockets. Each peeks at the first byte and can complete a ready HTTP response in place. Pending requests, TLS and Mumble keep independent tasks. The listener still limits admission to 96 pending handshakes or voice sessions.

| Native HTTP client | Requests/s | Median / p95 before (µs) | Median / p95 after (µs) | Throughput wins |
| --- | ---: | ---: | ---: | ---: |
| 1 worker | 11,563 → 11,729 | 65.2 / 90.9 | 64.9 / 95.0 | 12/24 |
| 8 workers | 36,736 → 39,635 | 179.5 / 280.3 | 162.5 / 258.6 | 21/24 |
| 32 workers | 37,833 → 44,539 | 756.3 / 1,005.1 | 622.3 / 999.8 | 23/24 |

At eight workers, median TCP connect time fell from 64.7 to 60.1 µs. The next interval, including socket options, writing the request and receiving the first byte, fell from 93.2 to 87.8 µs. Server cycles per request fell 13.7%. One worker had a 4.1 µs higher total p95. At 32 workers, connect p95 rose from 149.6 to 159.3 µs.

The original Python control gave a 5.46% gap even between byte-identical EXEs (4,842 vs 5,106 requests/s, 12 pairs). With the native client, identical EXEs differed by 0.19% (36,378 vs 36,308). The earlier P2 result alone cannot establish a server regression.

The Python TCP control ran 72 pairs per size with eight workers. At 320 requests the median rose 6,422 → 6,962 requests/s (p95 1.447 → 1.432 ms). At 1,600 it fell 8,278 → 8,010 (−3.2%, p95 1.341 → 1.339 ms). Each build won 36 long rounds. The median of the 72 paired changes was −0.11%. This control shows no consistent speedup.

An additional 24 alternating pairs timed the processes around `server_benchmark.http_trial(port, 8, 200, True)` using `timer_benchmark.process_cycles` after the same Lua warm-up. Divide each cycle delta by 1,600. The client consumed 867,604 → 874,790 cycles per request and the server 274,458 → 268,292 (−2.2%). These instrumented rounds ran at 5,651 → 5,992 requests/s, separate from the 72 pairs.

The standard controls used 14 round pairs across both launch orders. All 13 Lua checksums matched. For 500 calls, named and hashed timings were 0.556 → 0.555 ms and 0.660 → 0.665 ms.

| Python client | Keep-alive requests/s | p95 (ms) | Fresh TCP requests/s | p95 (ms) |
| --- | ---: | ---: | ---: | ---: |
| 1 worker | 11,736 → 10,898 | 0.055 → 0.050 | 86 → 84 | 21.13 → 19.56 |
| 8 workers | 17,669 → 17,542 | 0.84 → 0.87 | 6,084 → 6,397 | 1.64 → 1.86 |
| 32 workers | 16,253 → 16,089 | 4.20 → 3.98 | 7,606 → 7,943 | 6.41 → 6.40 |

### Reproduce the TCP comparison

Build each revision with `cargo build --release --locked --bin fxserver-rust` and copy the binaries to `before.exe` and `after.exe`. Run from the newer checkout. Repeat each command with the EXEs reversed and distinct output names. Run the Python TCP control three times per launch order. For an identical-build control, pass a copy of `before.exe` as the second build.

```powershell
python -B tools/benchmarks/tcp_phases.py eight.json before.exe after.exe
python -B tools/benchmarks/tcp_phases.py one.json before.exe after.exe --workers 1
python -B tools/benchmarks/tcp_phases.py many.json before.exe after.exe --workers 32 --count 50
python -B tools/benchmarks/rust_pair_benchmark.py tcp.json before.exe after.exe --tcp-control
python -B tools/benchmarks/rust_pair_benchmark.py controls.json before.exe after.exe
```

All HTTP trials use loopback `/dynamic.json`. The native client opens a fresh socket per request, checks each response against the reference body and waits for EOF. Latency ends at the final chunk. Throughput includes close and validation. Cycle counts cover the full client invocation, including one reference request. The harness verifies the same JSON digest across both builds. Each native run discards a warm-up pair and alternates 12 measured pairs, with 1,600 requests per round at eight workers. Values are medians of round statistics. The Python controls also load the Lua fixtures and use Python’s HTTP parser. Neither setup measures game latency.

## Network and game ticks

Windows 11 x64, i7-13700H, release builds [b1c9d90f](https://github.com/Pandatean/FxServer-Rust/commit/b1c9d90f99e6a1b57f760bd806a18bbbd8a4908a) → [28d43178](https://github.com/Pandatean/FxServer-Rust/commit/28d431785cfb2f4adf0ebf7e987d3b791580e552). [Raw samples](observations/2026-12-14/p2.json). Each cell shows median / p95 in µs, aggregated by taking the median across 11 alternating pairs after one warm-up pair.

| Synthetic workload | Before | After |
| --- | ---: | ---: |
| OneSync frames for 96 players in 8 buckets | 1,014.2 / 1,056.7 | 332.8 / 355.2 |
| World lock held across those frames | 1,007.5 / 1,049.2 | 280.4 / 303.2 |
| 100 owner selections from 96 candidates | 2,472.3 / 2,566.4 | 83.2 / 94.5 |
| Parse and re-encode a 4,093-bit node | 11.4 / 12.4 | 0.7 / 0.8 |
| One changed key among 2,048 global keys | 127.5 / 138.3 | 0.8 / 1.0 |
| No changed keys, same bag | 130.9 / 137.7 | <0.1 / 0.1 |
| 192 session lookups in 1,024 slots | 136.8 / 145.8 | 7.0 / 7.2 |
| Radius query, 96 coincident players | 0.8 / 0.9 | 0.6 / 0.7 |
| Radius query, 1,024 scattered vehicles | 16.0 / 22.5 | 13.7 / 18.2 |
| 64 encrypted Mumble packets on established routes | 40.8 / 43.3 | 18.9 / 19.8 |
| Public `/players.json`, 192 entries | 260.3 / 299.6 | 12.2 / 13.1 |
| Record a tick during a 384-resource metrics scrape | 271.3 / 329.2 | 0.1 / 0.2 |

All 12 checks were stable across both builds. The frame probe counts fragment bytes and excludes socket delivery. Lock time sums the holds per round. Mumble includes packet sealing and opening with no audio forwarding. The metrics probe times one counter write 100 µs into a concurrent scrape. Zero-duration samples are below the 0.1 µs timer resolution. Median process cycles across this fixed suite fell from 1,325 to 293 million. Live server CPU usage depends on the workload.

**Two-client check.** Two local FiveM 3889 clients ran [the same fixture](../tests/fixtures/onesync-state-bags) on each build with OneSync Big, extended IDs and population off. Both matched all 19 reference records covering visibility, owner changes, rejected writes and deletion. Each accepted 100/100 subsequent writes with `statebag_probe_rate 100`. Check the server log with `python -B tools/onesync/onesync_delivery.py state-soft server.log`.

**Wire checks.** [Replay](../tools/onesync/onesync_replay.py) matched 540 reference records with default acknowledgements and 540 with `--arq`, covering 13- and 16-bit IDs. The two intentional `RemoveBlip` differences remained in each of four configurations. Pass the clone dictionary and repeat `--case` for `rpc_inventory`, `onesync-entity-creation`, `onesync-entity-release`, `entity-attachment-query`, `onesync-train-deletion`, `onesync-player-control` and `onesync-vehicle-access`.

**Startup controls.** Across 14 warm pairs with 512 manifests and 128 Lua VMs, readiness took 403.8 → 405.7 ms (6 wins). First pairs were 835 → 459 and 399 → 678 ms in opposite launch orders. Peak working set was 84.65 → 84.64 MiB. Refresh took 54.2 → 56.2 ms. Separate 128-VM idle runs used 8.17 → 8.35 million cycles/s. The file batch took 12.0 → 13.3 ms and 32 outbound requests took 3.60 → 4.77 ms on one connection. No startup improvement was established.

**Lua and HTTP controls.** All 13 Lua checksums matched across both orders. For 500 iterations, named calls took 0.652 → 0.563 ms and hashed calls took 0.715 → 0.709 ms. The combined registry probe took 15.35 → 15.93 ms. Separately, 5,000 `GetResourcePath` reads with an equality check took 1.675 → 1.668 ms. Eight keep-alive workers served 16,482 → 16,525 requests/s (p95 0.92 → 0.96 ms). With fresh TCP, eight workers served 6,864 → 5,252 requests/s (p95 1.53 → 1.61 ms) over 320 requests per round. The first extended TCP control timed out on connect. After the loopback connections cleared, 12 more rounds gave 4,349 → 5,324 requests/s at 320 requests and 6,097 → 5,773 at 1,600 (p95 1.56 → 1.54 ms). The short-run direction varied.

### Reproduce P2

Use the release build and control commands [below](#runtime-and-refresh) with the current tools. Run `runtime_scaling.py` with `--rounds 8` and the standard controls in both launch orders. Run the separate TCP control once and `resource_performance.py` with `--rounds 7 --cases idle registry`. The control suite uses `/dynamic.json`. The player roster probe measures serialization separately.

For the tick comparison, [2e53bea5](https://github.com/Pandatean/FxServer-Rust/commit/2e53bea50d5449b589dbfd0138fec55902f29ab0) adds instrumentation to the baseline. This PowerShell example uses the updated checkout, adds the two extra tests to a temporary baseline copy and compares both builds.

```powershell
$base = Join-Path $env:TEMP "p2-$([guid]::NewGuid())"
New-Item -ItemType Directory $base
git archive --format=tar -o "$base/source.tar" 2e53bea
tar -xf "$base/source.tar" -C $base
git diff 16da1e1 28d4317 --output="$base/extra.patch" -- src/server/onesync/replication/tests.rs src/server/voice.rs
git -C $base apply --no-index --ignore-whitespace extra.patch
foreach ($version in 'before','after') {
    $root = if ($version -eq 'before') { $base } else { $PWD.Path }
    $messages = cargo test --manifest-path "$root/Cargo.toml" --release --locked --bin fxserver-rust --no-run --message-format=json
    $binary = $messages | ForEach-Object { $_ | ConvertFrom-Json } | Where-Object executable
    Copy-Item -LiteralPath $binary.executable -Destination "$base/$version-full.exe"
}
python -B tools/benchmarks/network_ticks.py "$base/ticks.json" "$base/before-full.exe" "$base/after-full.exe" --rounds 11
```

## Runtime and refresh

Windows 11 x64, i7-13700H, release builds [4a3b3d12](https://github.com/Pandatean/FxServer-Rust/commit/4a3b3d12979c0f2807e271025f34c0ac6f979e60) → [89a38883](https://github.com/Pandatean/FxServer-Rust/commit/89a38883c65485c22e212f3e3a461161cd9a1d3c). [Paired samples](observations/2026-12-14/p1.json). Times are medians in ms unless noted. Startup ends at a successful loopback `/info.json`.

| Workload | Before | After |
| --- | ---: | ---: |
| Warm startup, 512 manifests and 128 Lua VMs | 398.7 | 386.1 |
| Refresh, same profile | 92.7 | 53.0 |
| 128 idle VMs, million CPU cycles/s | 30.55 | 22.71 |
| Start with 128 files, `tree/**/*` | 67.2 | 59.8 |
| Start with a 48 MiB RPF input | 86.1 | 72.8 |
| Download four 16 MiB streams concurrently | 27.6 | 25.6 |
| 50 extended JSON decodes | 16.52 | 14.29 |
| 16 binary reads of 1 MiB | 17.79 | 11.89 |
| 8,192 KVP reads, 1,024 / 2,048 keys | 1.40 / 2.97 | 1.39 / 2.44 |
| 8,192 reads with a hot set, scan and writes | 2.25 | 1.93 |
| 32 sequential outbound GETs to a local keep-alive server | 227.7 | 4.1 |

**Runtime.** Two runs of five alternating pairs with opposite first builds. Startup excludes each first pair (939 / 577 and 402 / 828 ms). Refresh rechecks literal manifest bytes and reruns dynamic manifests. For 40 waits of 20 ms, median p95 lateness was 10.5 → 11 ms. Each KVP sum was 8,192. Outbound requests used 32 → 1 TCP connections. Local connection setup varied widely.

**Events.** The first run timed 1,000 empty events at 3.35 → 4.58 ms with one listener. The second checked delivery counts in every VM and measured 2.88 → 2.81 ms (one), 10.59 → 10.24 ms (four) and 45.95 → 46.25 ms (16). A separate single-listener startup probe took 2.91 → 2.83 ms. No consistent single-listener gain.

**Files.** Seven pairs after warm-up for idle, wildcard and archive cases. The Lua-only wildcard stayed near 53 ms. Peak archive working set was 62.77 → 62.85 MiB. All RPF and stream hashes matched. Concurrent downloads improved in five of nine pairs. The optional Node and .NET Framework lifecycle suites passed all seven tests.

**Licensed game child.** Three alternating pairs took 12.392 → 12.196 s (two wins). An earlier first run of the final child took 16.67 s. The dashboard, setup and downloads are excluded. Launch the [bridge-enabled Rust host](svadhesive.md) from an isolated profile with `txRuntime\FXServer.exe +set txAdminServerMode true +exec server.cfg` and `FXSERVER_STARTUP_PROFILE=1`. The Windows 38781 profile discovered 525 resources and reported 141 started. Official authentication and a licensed RoadPhone shared Lua export passed on every paired run. The private fixture is excluded. The account could not start the separate ped.

In three additional serial vs four-worker pairs with the same timing instrumentation, locked SHA-256 verification took 126.2 → 88.5 ms. The authentication round trip took 307.6 → 280.5 ms and varies with the network.

**Controls.** All 13 Lua checksums matched. Across both launch orders, 500 named iterations took 0.593 → 0.613 ms and hashed calls took 0.718 → 0.719 ms. Small file reads took 102.76 → 102.88 ms. Eight keep-alive workers served 18,075 → 18,049 req/s (p95 0.84 → 0.77 ms). Fresh TCP fell from 5,085 to 3,194 req/s (p95 1.66 → 2.02 ms). The direction flipped between launch orders. In 12 extra rounds at 1,600 requests each, eight fresh TCP workers served 6,081 → 6,212 req/s (p95 1.585 → 1.587 ms).

Build each revision with `cargo build --release --locked --bin fxserver-rust`. Save the executables separately. Run from the updated checkout, then repeat the runtime and control commands in reverse order.

```powershell
python -B tools/benchmarks/runtime_scaling.py runtime.json before.exe after.exe
python -B tools/benchmarks/resource_performance.py files.json before.exe after.exe --rounds 7 --cases archive shared_glob glob events idle pack cancel
python -B tools/benchmarks/resource_performance.py packs.json before.exe after.exe --rounds 9 --cases pack
python -B tools/benchmarks/rust_pair_benchmark.py controls.json before.exe after.exe
python -B tools/benchmarks/rust_pair_benchmark.py tcp.json before.exe after.exe --tcp-control
```

## Startup scaling

Windows 11 x64, i7-13700H, release builds [29a2f015](https://github.com/Pandatean/FxServer-Rust/commit/29a2f0150f7713a2b5f46332e7f91d66bb37f476) → [09b1b63a](https://github.com/Pandatean/FxServer-Rust/commit/09b1b63ac89503b931073044f4975d80344b6e5e). Launch times are medians to the first successful loopback `/info.json` response across nine alternating pairs after one warm-up. Excludes installation, txAdmin, authentication and joins.

| Workload | Before | After | Time saved |
| --- | ---: | ---: | ---: |
| `exec @`, 128 manifests, one started | 105.1 ms | 75.3 ms | 28.3% |
| `exec @`, 512 manifests, one started | 279.1 ms | 170.9 ms | 38.8% |
| Same, 25% dynamic manifests | 276.3 ms | 187.9 ms | 32.0% |
| Direct CFG, 512 manifests | 166.1 ms | 130.5 ms | 21.4% |
| 128 scripts across 128 VMs, direct CFG | 454.3 ms | 392.4 ms | 13.6% |
| Same via `exec @` | 438.8 ms | 354.7 ms | 19.2% |

Freeroam with OneSync and Mumble took 41.9 → 56.9 ms in the short run. In 50 more pairs the median was 45.7 → 46.3 ms, with 23 wins for the new build. There was no consistent gain on this small profile. Starting 128 resources without scripts also changed little (74.6 → 75.5 ms, then 61.3 → 61.7 ms in 21 more pairs).

`exec @` reuses unchanged literal declarations after checking paths and file contents. Dynamic manifests run again. Direct CFG with 128 VMs used 87.3 → 83.2 MiB peak working set.

Set `FXSERVER_STARTUP_PROFILE=1` for the ten slowest resources by measured time. The four stages cover manifest loading, VM creation, native and helper registration, and initial Lua execution. Nested starts count once. The 128-VM `exec @` profile spent 210 ms in registration out of 275 ms measured across those stages.

| Stream files | First build, ms | Warm start, ms | Warm download p95 per file, ms | Cache, MiB |
| --- | ---: | ---: | ---: | ---: |
| 256 × 16 KiB | 74.9 → 75.2 | 60.2 → 61.1 | 0.152 → 0.130 | 0.05 → 0.05 |
| 512 × 8 KiB | 91.7 → 74.8 | 74.6 → 50.2 | 0.138 → 0.121 | 0.09 → 4.13 |
| 1,024 × 4 KiB | 135.5 → 79.0 | 103.0 → 60.2 | 0.191 → 0.158 | 0.18 → 4.26 |
| 1,024 × 31 KiB | 149.0 → 121.4 | 123.5 → 80.5 | 0.173 → 0.160 | 0.19 → 31.26 |
| 1,024 × 32 KiB | 74.8 → 72.6 | 45.1 → 54.6 | 0.163 → 0.152 | 32.26 → 32.26 |

The 512-file trigger supplements the 32 MiB threshold. First builds used three empty caches per build with a warm OS file cache. Parallel packing used 36–48% more CPU cycles on newly eligible cases. The full 4 MiB download over 1,024 requests took 66.1 → 72.9 ms. The 32 MiB warm result varied (46.3 → 46.1 ms in 21 extra pairs). All advertised and downloaded hashes matched, including after a same-size edit with a changed timestamp. A change that preserves path, length and timestamp can leave the stream cache stale.

**Controls.** All 13 Lua checksums matched. Pooling both launch orders, 500 named iterations took 0.558 → 0.598 ms and hashed iterations took 0.709 → 0.676 ms. Eight keep-alive workers delivered 18,839 → 19,699 req/s (p95 0.74 → 0.72 ms). Fresh TCP varied with workload. Throughput fell from 6,949 to 6,909 req/s (p95 1.32 → 1.41 ms) and from 8,693 to 7,868 with 1,600 requests per round (p95 1.24 ms on both). The 1,024-file configuration response took 0.136 → 0.209 ms.

[Startup samples](observations/2026-12-14/startup.json) · [Control samples](observations/2026-12-14/controls.json). The separate `stages` series compares `058b882`, `0cc27b3`, `13cb5b7` and `09b1b63` in that order. The `repeat` series reruns the no-script and 32 MiB cases with reversed launch order.

Build each revision with `cargo build --release --locked --bin fxserver-rust` and save separate EXEs. Use a clean [server-data setup](../tools/setup-server.ps1) for Freeroam. Run from the updated checkout.

```powershell
python -B tools/benchmarks/startup_scaling.py paired.json before.exe after.exe --server-data server-data
python -B tools/benchmarks/startup_scaling.py freeroam.json after.exe before.exe --server-data server-data --suite freeroam --rounds 50
python -B tools/benchmarks/rust_pair_benchmark.py controls.json before.exe after.exe
python -B tools/benchmarks/rust_pair_benchmark.py reversed.json after.exe before.exe
python -B tools/benchmarks/rust_pair_benchmark.py tcp.json before.exe after.exe --tcp-control
python -B tools/benchmarks/resource_performance.py resources.json before.exe after.exe --cases idle config pack
```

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

Windows 11 x64 · i7-13700H · [Preview 15](https://github.com/Pandatean/FxServer-Rust/releases/tag/v0.1.0-preview.15) · [Raw samples](observations/2026-12-14/preview15.json)

With 128 Lua resources, the median time to all startup markers and a valid `/dynamic.json` response was 1,150 ms on stock and 518 ms on Rust (−54.9%). Rust finished first in all five pairs after one warm-up pair. Both servers were already installed. Stock authenticated its license. Rust ran standalone without Escrow. This includes polling time and excludes txAdmin.

Rust finished 17 of 18 Lua workloads faster in both launch orders. All checksums matched. Times are medians over 18 batches per server. Negative changes mean less time.

| Lua workload | Iterations | Stock ms | Rust ms | Change |
| --- | ---: | ---: | ---: | ---: |
| Lua arithmetic | 25,000 | 0.168 | 0.054 | -67.6% |
| GetHashKey | 25,000 | 2.853 | 1.641 | -42.5% |
| GetConvarInt | 25,000 | 10.108 | 4.690 | -53.6% |
| Resource state | 25,000 | 3.936 | 1.491 | -62.1% |
| Lua simulation | 25,000 | 1.263 | 0.849 | -32.8% |
| Named natives | 500 | 1.089 | 0.619 | -43.1% |
| Native hashes | 500 | 0.797 | 0.710 | -10.9% |
| Resource registry | 5,000 | 28.434 | 21.389 | -24.8% |
| KVP reads | 5,000 | 9.181 | 2.777 | -69.8% |
| KVP mutations | 2,000 | 14.840 | 8.183 | -44.9% |
| KVP scan | 300 | 2.882 | 2.409 | -16.4% |
| Resource files | 1,000 | 143.608 | 104.110 | -27.5% |
| Password check (mixed) | 3 | 275.796 | 269.326 | -2.3% |
| Implicit integer | 2,000 | 0.652 | 0.453 | -30.5% |
| Explicit integer | 2,000 | 0.724 | 0.458 | -36.8% |
| KVP misses | 2,000 | 1.121 | 0.376 | -66.5% |
| Mutations and flush | 2,000 | 17.014 | 9.465 | -44.4% |
| Retained writes and flush | 2,000 | 9.081 | 5.805 | -36.1% |

Loopback HTTP medians across 14 rounds. Each cell gives requests/s and p95 in ms. The status bodies were 126–127 bytes on stock and 126 bytes on Rust. Stock closed some keep-alive connections.

| HTTP workers | Stock | Rust | Throughput change |
| --- | ---: | ---: | ---: |
| Keep-alive × 1 | 663 / 12.46 | 7,447 / 0.19 | +1024.0% |
| Keep-alive × 8 | 8,784 / 1.87 | 12,761 / 1.28 | +45.3% |
| Keep-alive × 32 | 9,894 / 6.63 | 12,061 / 5.23 | +21.9% |
| Fresh TCP × 1 | 82 / 16.85 | 86 / 16.81 | +5.2% |
| Fresh TCP × 8 | 5,193 / 1.83 | 5,655 / 1.77 | +8.9% |
| Fresh TCP × 32 | 7,425 / 6.54 | 7,695 / 6.20 | +3.6% |

At eight fresh TCP workers the Python result changed direction with launch order (5,338 → 4,022 and 5,176 → 6,348 requests/s). A separate native client measured **26,992 → 40,421 requests/s (+49.8%)**, p95 349 → 253 µs. Rust won all 24 pairs. These tests measure local server workloads. They do not predict gameplay latency or player capacity.

### Reproduce Preview 15

Run the downloaded EXE with `--setup` first. Use the original Windows 38781 binary for `$stock`, Preview 15 for `$rust` and a private `CFX_BENCH_LICENSE_KEY` for the temporary stock CFG.

```powershell
python -B tools/benchmarks/stock_startup.py --stock $stock --rust $rust --output startup.json
python -B tools/benchmarks/server_benchmark.py --stock $stock --rust $rust --output base.json
```

Repeat the second command with each of `--dispatch-only`, `--kvp-misses` and `--kvp-flush`. Run all four again with `--reverse-order` and unique output names. For the native comparison compile `tools/benchmarks/tcp_phases.rs` with `rustc --edition=2024 -O`. Use `server_benchmark.launch` with empty resources for each server and `tcp_phases.sample(driver, server, 8, 200)` for one warm-up and 12 alternating pairs per launch order. Check the response digest within each server.

[Earlier comparison](observations/2026-12-12/stock-vs-rust.json)

## Resource startup

On a Ryzen 5 5500, starting 128 resources without scripts took 245 ms on `dcbf5b6` and 821 ms on `cc8a427`. Peak working set fell from 84.1 to 11.9 MiB. Fresh TCP throughput fell 8.3% in one control.

[Raw data](observations/2026-12-13/resources/) · [Reproduce](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/benchmarks.md#reproduce-the-resource-tests) · [Earlier measurements](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/benchmarks.md#earlier-measurements)

## Callback, proxy and synchronization update

On December 25, 2026 [rust_pair_benchmark.py](../tools/benchmarks/rust_pair_benchmark.py) compared release builds of `ccfef9284` and the update on the same Windows PC. Lua times are in milliseconds.

| Lua workload | Before | After |
| --- | ---: | ---: |
| Named natives | 0.621 | 0.555 |
| Hashed natives | 0.690 | 0.671 |
| Resource state | 1.225 | 1.195 |
| Registry | 16.145 | 17.008 |
| KVP writes | 9.152 | 8.624 |
| Files | 129.553 | 135.063 |

Keep-alive HTTP reached 15,012 → 15,014 requests/s with 32 connections. Fresh TCP connections varied too much for a conclusion (3,092 → 5,249 with eight). The registry and file results were 5% and 4% slower in this single comparison. No speedup is claimed.
