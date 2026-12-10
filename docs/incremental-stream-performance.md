# Ten-minute stock startup and incremental clothing pack cache

The stock comparison used all three original NonBrandedMaleV4 resources and a 600-second readiness deadline. The installed txAdmin profile already had restarter.resourceStartingTolerance set to 600 seconds. A separate disposable txAdmin profile used that same value, loopback endpoints and the installed stock executable. The clock started at supervisor launch and stopped at the first successful /info.json listing all three resources. Each empty server cache was followed by a fresh process with that cache. The OS file cache was uncontrolled.

| Windows runtime | Successful cold / warm trials | Empty cache, median s | Existing cache, median s |
| --- | ---: | ---: | ---: |
| Installed FXServer 38435 under txAdmin, tolerance 600 s | 3 / 3 each | 29.22 | 19.09 |
| Installed FXServer 38435, direct launch | 3 / 3 each | 47.44 | 16.97 |
| Pinned reference FXServer 38781, direct launch | 3 / 3 each | 55.92 | 16.81 |

These direct and supervised campaigns ran at different times on a shared Windows host. Timings include process startup and stock authentication. Direct 38781 cold launches ranged from 18.70 to 64.28 s. The old Rust executable from c02a18a exited on its own with code 101 after 2.25, 2.34 and 2.52 s, with the same 600-second allowance. That executable was the baseline in the earlier report.

The installed stock index contained 3,608, 360 and 372 names respectively. The Rust registry contained 3,608, 360 and 274. The extra 98 names in the stock skins index were PNG files. For the six duplicated YTD basenames, five selected hashes agreed. Stock selected different bytes for mp_fm_skin_f_up_lat.ytd. These coverage and selection differences preclude a byte-for-byte stock/Rust performance ratio.

## Incremental cache

Previously a single edit invalidated the entire resource pack. Resources with at least 256 MiB and 16 automatic stream files now use 16 stable groups selected by a hash of the lowercased basename. A stream header sidecar follows its asset. Each group has its own snapshot and atomically replaced file. Unchanged groups stay available, including to downloads already in progress. A valid older monolithic cache remains usable. Its first invalidation builds the partitioned layout once. Smaller resources keep the existing layout.

The paired Rust test used a private copy of the complete clothing pack. During each trial the test replaced the 378,777-byte accs_diff_000_a_uni.ytd in part 1 with a different 516,012-byte YTD from the same directory. It then restarted again unchanged, added a PNG preview to part 1 and restarted once more. Both Rust versions exclude that preview from their streaming registries. Build order alternated. The byte counts measure sizes of new or replaced cache files; they are independent of OS-level write amplification.

| Launch to verified HTTP readiness, four paired trials | Previous median s | New median s | Previous cache bytes replaced | New cache bytes replaced |
| --- | ---: | ---: | ---: | ---: |
| Empty cache | 6.277 | 3.473 | 3,857,204,640 | 3,857,206,110 |
| First restart after creation | 0.242 | 0.905 | 0 | 0 |
| One texture replaced | 7.155 | 1.284 | 3,443,915,525 | 278,394,140 |
| Next unchanged restart | 0.176 | 0.172 | 0 | 0 |
| One PNG preview added | 2.766 | 0.154 | 3,443,915,634 | 1,479,122 |

The texture edit replaced 91.9% fewer cache bytes and improved readiness in all four pairs. Both builds served all 4,242 changed-workload downloads with matching source and advertised hashes. The preview change updated the metadata index. Immediate restart after cold creation slowed in this campaign. The later unchanged restart had similar medians. Wall times varied with host and OS cache state.

## Eight simultaneous asset downloads

Each build served the full 3,854,007,785 bytes through eight authenticated loopback HTTP connections. The clients checked all 4,242 advertised hashes on every pass. After a warmup, build order alternated for three measured pairs. Wall time includes HTTP and client-side SHA-1 verification. The throughput median rose from 3,071 to 3,393 decimal MB/s, and median trial p95 file latency fell from 6.82 to 5.36 ms. The full transfer median fell from 1.255 to 1.136 s. This measures a warm server cache and a local client harness; it does not measure internet throughput or time to render clothing. The three steady-cache launches per build in this campaign had readiness medians of 0.158 and 0.149 s.

## Controls and reproduction

The normal server benchmark produced matching checksums on all 13 Lua workloads, with nine batches per probe. Named native call medians moved from 0.820 to 0.891 ms and hash-dispatched calls from 0.660 to 0.676 ms. The control ran the previous build first. Each HTTP cell summarizes seven trials.

| HTTP / clients | Previous req/s | New req/s | Previous p95 ms | New p95 ms |
| --- | ---: | ---: | ---: | ---: |
| keep_alive/1 | 12174 | 12283 | 0.088 | 0.080 |
| keep_alive/8 | 15892 | 15825 | 1.001 | 0.993 |
| keep_alive/32 | 14577 | 14869 | 4.564 | 4.559 |
| new_tcp/1 | 65 | 65 | 16.455 | 16.408 |
| new_tcp/8 | 5912 | 6898 | 1.572 | 1.610 |
| new_tcp/32 | 7097 | 7433 | 6.672 | 6.633 |

Formatting and Clippy passed. Debug and release each passed 247 tests with 40 ignored. An initial release run timed out in the state-bag transport test; the full release rerun passed. The two Rust startup logs matched all 63 parity scenarios. The local launcher started all three resources both with the prior warm cache and with the new 33-file cache layout.

[Raw observations and reproduction drivers](incremental-stream-evidence.zip) include the 600-second stock and Rust startup tests, per-stage cache replacements, HTTP transfers, Lua controls and stock inventory. Build e1ce65a and this revision separately with cargo build --release --locked, saving the executables as previous.exe and split.exe. For the pre-cache baseline use c02a18a. With the drivers extracted into a new empty directory outside the repository, use the repository root as PYTHONPATH. The edit test copies the supplied resources to its own fixture directory and modifies that copy. Allow disk space for the fixture and the caches. For the stock driver use Windows, Python 3.12+, psutil and bcrypt, a stock FXServer executable, and CFX_BENCH_LICENSE_KEY in the process environment. The temporary txAdmin profile has a loopback admin interface and a 600-second resource-start tolerance. Some auxiliary stock direct launches overlapped compilation and test activity; absolute timings vary by host load.

~~~powershell
$env:FX_PACK_ROOT = 'C:/Users/Admin/Downloads/NonBrandedMaleV4'
$env:PYTHONPATH = (Get-Location).Path
python -B tools/stream_pack_benchmark.py $env:FX_PACK_ROOT original.json C:/bench/base.exe --resources xsnb_male_v4-part1 xsnb_male_v4-part2 xsnb_skins_v4 --startup-timeout 600
python -B C:/bench/drivers/edit.py 4 C:/bench/previous.exe C:/bench/split.exe
python -B C:/bench/drivers/parallel_http.py C:/bench/previous.exe C:/bench/split.exe
$env:FX_STOCK_BINARY = 'C:/stock/FXServer.exe'
python -B C:/bench/drivers/supervised.py
~~~
