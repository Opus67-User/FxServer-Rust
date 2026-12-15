# Resource startup and runtime paths

The [final dev comparison](#final-dev-build-2710455-to-500383d) covers the release after the follow-up fixes. The primary comparison uses `2710455` (fresh main) and `6bf6389` (eight changes before integrating concurrent development). A second comparison below isolates the changes against the concurrent `dev` commit `369ed0e`. Both were run on Windows 11 Pro, Ryzen 5 5500, 12 logical CPUs, 16 GiB RAM, Rust 1.100.1, Python 3.12.14 and Node 22.23.3. Both releases ran on the same host over loopback. The server and client used the same CPUs. The measurements cover local workloads. They establish neither stock parity nor live multiplayer behavior.

## Changes

- Thirteen fixed Lua chunks use the existing built-in bytecode loader. Each call site retains its own source name. Each resource still loads a separate function and supplies its own environment, bindings and arguments. Dynamic chunks and resource files stay on their original loading paths. During regression testing a 10,000-iteration hash workload slowed by 2.9%. The final revision defers reading fallback bytes until a convar lookup misses, preserves binary values and NUL truncation, and checks the second native argument type once.
- The manifest shortcut accepts a small allowlist of one-line quoted declarations, bounded to 16 KiB and at most 128 lines with declarations. The metadata and script limits therefore still hold. Escapes, embedded NULs, tables, comments, unknown keys and expressions send the entire original source to Lua. Both paths apply the filename-based `is_cfxv2` marker.
- The stream catalog writes sorted selected names and borrowed metadata directly to the JSON serializer. It retains the distinction between pre-registered assets and files selected for advertisement. Header and non-header entries preserve field names and order.
- The Lua scheduler updates its local queue during callbacks and publishes the earliest remaining deadline once on return from the outer tick. Cancellation, budget exhaustion and nested scheduling still use the local queue.
- After session authorization, plain configurations can reuse a full response and one single-resource response per package snapshot, up to 8 MiB each. Changes to package membership discard both slots, including changes to archives without streams. The server URL and OneSync mode must match. Escrow, file-server mappings and multi-resource filters bypass the cache.
- Node and managed hosts share the earliest wake time until a timer, managed activity or host membership changes. Sleeping hosts avoid dispatch while child exit checks retain tick cadence. Explicit ticks, managed replies, active polling and profiling remain on the regular path.
- A zero-delay index lets Node process immediate timers without scanning later deadlines. A due delayed timer or invalidated deadline uses the ordered map. Callbacks still see a snapshot, with a second check for cancellation or refresh.
- Packed HTTP responses can join an in-flight read of the same pack, absolute offset and length. Only chunks of at least 64 KiB participate. Each pack tracks at most 128 keys and 64 followers per key. Overflow reads independently. Completion removes the entry even when the first client disconnects. No completed file data is retained in the index.

## Reproduction

Build both checkouts with `cargo build --release --locked` and copy their server executables to an external directory as `before.exe` and `after.exe`. Run from the candidate checkout with `NODE_EXECUTABLE` set to an absolute Node 22 path. Set `$out` to that directory, `$base` to the clean baseline checkout and `$env:FX_CLASSIC_REFERENCE` to the stock reference assembly used in the managed lifecycle test. Use Python with assertions enabled. Use the drivers from the latest `dev` revision for `--lua-cases`. The primary candidate predates that command-line flag.

```powershell
$bench = 'tools/benchmarks'
$a = "$out/before.exe"
$b = "$out/after.exe"
$managed = "$out\managed"
New-Item -ItemType Directory -Force $managed | Out-Null
$csc = "$env:SystemRoot\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
& $csc /nologo /target:library "/out:$managed\CitizenFX.Core.Server.dll" tools\managed\Core.cs
& $csc /nologo "/r:$managed\CitizenFX.Core.Server.dll" "/out:$managed\Host.exe" tools\managed\Host.cs
& $csc /nologo /target:library "/r:$env:FX_CLASSIC_REFERENCE" "/out:$managed\Starter.net.dll" tests\fixtures\mono_starter\Starter.cs
python -B "$bench/runtime_paths.py" "$out/stages.json" $a $b --cases profile128 catalog --rounds 7
python -B "$bench/runtime_paths.py" "$out/paths.json" $a $b --cases config largeconfig pack --rounds 5 --batches 5
python -B "$bench/runtime_paths.py" "$out/packs_repeat.json" $b $a --cases pack --rounds 7 --batches 7
python -B "$bench/startup_scaling.py" "$out/start.json" $a $b --rounds 5 --suite startup
python -B "$bench/runtime_paths.py" "$out/hosts.json" $a $b --cases hosts0 hosts8 hosts32 idle8 managed8 --managed $managed --rounds 3 --seconds 4 --parallel-hosts
python -B "$bench/runtime_paths.py" "$out/js.json" $a $b --cases node0 node1000 node10000 --node-sources "$base/src/scripting/node.js" src/scripting/node.js --rounds 5
python -B "$bench/http_stability.py" "$out/lua.json" $a $b --lua-control
python -B "$bench/http_stability.py" "$out/longlua.json" $b $a --lua-control --native-iterations 10000
python -B "$bench/http_stability.py" "$out/store.json" $a $b --lua-control --lua-cases state registry kvp kvpmutation kvpscan files
python -B "$bench/http_stability.py" "$out/warmed.json" $a $b --established
python -B "$bench/rust_pair_benchmark.py" "$out/tcp.json" $a $b --tcp-control
python -B "$bench/timer_benchmark.py" $a $b "$out/timers.json"
python -B "$bench/rust_pair_benchmark.py" "$out/http.json" $a $b
python -B "$bench/rust_pair_benchmark.py" "$out/http_rev.json" $b $a
python -B "$bench/startup_scaling.py" "$out/streams.json" $a $b --rounds 5 --suite streams
python -B "$bench/resource_performance.py" "$out/downloads.json" $a $b --rounds 5 --cases config pack
python -B -c "import sys; sys.path.insert(0,'tools/benchmarks'); from pathlib import Path; from resource_performance import fixture; fixture(Path(r'$out/pack'),'pack')"
python -B "$bench/stream_pack_benchmark.py" "$out/pack/resources" "$out/ranges.json" $a $b --resources probe000 --trials 3 --verify --ranges
```

## Main comparison, `2710455` to `6bf6389`

The tables show medians, baseline → candidate (relative change). Lower is better except for throughput. Mcycles are millions of CPU cycles. The comparison measures the combined changes. It cannot attribute a percentage of the overall change to each edit.

The startup table uses five warm trials per binary after a prime. Direct and `@` configurations with 128 or 512 discovered resources start one resource. The VM cases start all 128 resources and distribute 128 scripts across the requested number of Lua states. The mixed fixture gives every fourth manifest a dynamic expression. Startup includes process launch through a successful status request. A separate profile uses seven process pairs with 128 Lua VMs and seven pairs with a primed catalog of 4,096 files. The latter requires local game mode to build client packages. A preliminary run without packaging returned zero and was excluded.

The configuration test checks 250 authenticated responses per process byte for byte, including the final CRLF. Each packed transfer group downloads one 16 MiB file, four different 16 MiB files, then eight copies of the same 16 MiB file. Reported MiB are process I/O counters, not physical storage traffic. Every body is SHA-1 checked. A separate range run used two authenticated requests per file and verified all 64 files (68,091,904 bytes) per build on the first warm trial. The streaming suite also checks files after an edit. The packed workload uses the median of five groups per server, then the median across five alternating pairs. The pack repeat reverses launch order with seven pairs of seven groups each. Configuration and stream startup use five pairs. Three first launches with an empty index precede the five warm runs for each stream layout. Each asset table includes the work of the entire phase.

Host rows measure the Rust server process only, excluding child processes, in millions of cycles per second over four seconds. The 0, 8 and 32 host fixtures run a busy Lua coroutine. The idle case has eight sleeping Node hosts without the active coroutine. The managed case uses eight trusted copies of the starter resource. Three pairs measure both servers over the same interval to reduce clock and load drift. A preliminary host probe failed on a stale status connection. The measured runs explicitly reconnect before checking all resource names. The five Node timer pairs measure the child process directly, with one active tick callback, 50 warmup ticks and 500 timed exchanges. The last callback must print the expected count. The Lua timer driver checks exact resume counts over 200 ticks. Its setup and cancellation times have whole-millisecond resolution.

The HTTP and Lua driver ran in both launch orders. HTTP entries pool 14 samples per build. Lua entries are elapsed milliseconds per batch, 18 batches per build. All 13 Lua checksums must match. The isolated Lua control alternates 12 process pairs and checks nine batches per process. For named and hashed dispatch the standard batch uses 500 iterations, the extended one uses 10,000. Established HTTP results reuse warmed connections for 16 trials. The repeat TCP probe uses 12 samples per setting with 8 workers and 40 or 200 new connections per worker. The unmodified executable was also run against a byte-identical copy before work began to check variability. The machine was shared and the Windows file cache was not flushed. A single median is not a bound on future performance.


All ten startup medians improved. Registration alone changed little despite the lower overall startup cost. The largest gains came from avoiding repeated work with thousands of delayed timers or configuration entries. With eight identical downloads the process read 46 MiB less per group in both trials. Single-file latency changed direction between runs. Four different files took longer in both grouped probes and less time with the independent download driver.

The 1,024-file layout at the 32 MiB packing threshold was slower to start on both first and warm launches. Server work fell from 1,140 to 1,041 Mcycles on the first launch and from 98.4 to 96.6 Mcycles on warm launches. The tables also show slower individual HTTP, Lua, stream download and idle measurements. The byte-identical control itself ranged from 5,991 to 6,148 requests/s with eight keep-alive workers and 30.205 to 33.515 ms per registry batch. This shows variability without ruling out a regression. The isolated registry workload remained 6.0% slower, so the final build below includes a further change to index conversion.

### Profiled stages

| Workload | Elapsed ms |
| --- | ---: |
| Manifest evaluation | 43.67 → 29.59 (-32.2%) |
| VM initialization | 11.11 → 11.18 (+0.6%) |
| Native registration | 319.53 → 318.61 (-0.3%) |
| Script loading | 59.34 → 61.61 (+3.8%) |
| Total profiled stages | 441.96 → 423.29 (-4.2%) |
| Warm packaging, 4,096 files | 42.84 → 37.76 (-11.9%) |

### Process start through status readiness

| Workload | Elapsed ms | Server Mcycles | Peak MiB |
| --- | ---: | ---: | ---: |
| direct128 | 162.95 → 137.20 (-15.8%) | 238.85 → 197.01 (-17.5%) | 12.36 → 11.79 (-4.6%) |
| at128 | 201.21 → 167.92 (-16.5%) | 371.40 → 312.61 (-15.8%) | 12.42 → 11.81 (-4.9%) |
| direct512 | 296.07 → 238.58 (-19.4%) | 767.66 → 554.52 (-27.8%) | 13.15 → 12.62 (-4.0%) |
| at512 | 438.52 → 370.35 (-15.5%) | 1,262.77 → 1,021.17 (-19.1%) | 13.25 → 12.73 (-3.9%) |
| at mixed | 456.80 → 412.91 (-9.6%) | 1,311.07 → 1,152.39 (-12.1%) | 13.44 → 13.44 (+0.0%) |
| vm0 | 149.73 → 138.72 (-7.4%) | 252.42 → 209.19 (-17.1%) | 12.45 → 12.02 (-3.5%) |
| vm1 | 186.71 → 168.38 (-9.8%) | 373.90 → 309.55 (-17.2%) | 14.45 → 14.40 (-0.4%) |
| vm16 | 239.06 → 210.15 (-12.1%) | 529.23 → 462.96 (-12.5%) | 22.91 → 22.71 (-0.9%) |
| vm128 | 555.22 → 543.94 (-2.0%) | 1,690.50 → 1,624.52 (-3.9%) | 82.97 → 81.86 (-1.3%) |
| at vm128 | 606.41 → 572.75 (-5.5%) | 1,861.14 → 1,747.97 (-6.1%) | 82.86 → 81.93 (-1.1%) |

### Authenticated configuration

| Workload | Median ms | p95 ms | Server Mcycles per 250 | Peak MiB |
| --- | ---: | ---: | ---: | ---: |
| 1,024 entries | 0.212 → 0.207 (-2.6%) | 0.283 → 0.269 (-5.1%) | 98.160 → 91.551 (-6.7%) | 18.203 → 17.363 (-4.6%) |
| 4,096 entries | 0.469 → 0.304 (-35.3%) | 0.687 → 0.417 (-39.3%) | 369.209 → 177.511 (-51.9%) | 23.211 → 20.410 (-12.1%) |

### Packed transfer groups

| Workload | Elapsed ms | Server Mcycles | Process reads MiB |
| --- | ---: | ---: | ---: |
| Single file | 32.68 → 35.55 (+8.8%) | 34.04 → 34.33 (+0.8%) | 16.00 → 16.00 (+0.0%) |
| Four different files | 74.82 → 77.91 (+4.1%) | 294.47 → 275.51 (-6.4%) | 64.00 → 64.00 (+0.0%) |
| Eight copies of one file | 134.85 → 121.49 (-9.9%) | 605.41 → 501.40 (-17.2%) | 128.00 → 82.00 (-35.9%) |
| Repeat, single file | 35.57 → 32.05 (-9.9%) | 35.53 → 35.30 (-0.7%) | 16.00 → 16.00 (+0.0%) |
| Repeat, four different files | 68.45 → 70.31 (+2.7%) | 271.27 → 276.00 (+1.7%) | 64.00 → 64.00 (+0.0%) |
| Repeat, eight copies of one file | 126.86 → 120.93 (-4.7%) | 611.17 → 489.24 (-20.0%) | 128.00 → 82.00 (-35.9%) |

### Server CPU with sleeping hosts

| Workload | Mcycles per second |
| --- | ---: |
| hosts0 | 32.81 → 33.17 (+1.1%) |
| hosts8 | 34.30 → 33.75 (-1.6%) |
| hosts32 | 43.30 → 41.04 (-5.2%) |
| idle8 | 21.19 → 20.48 (-3.4%) |
| managed8 | 35.02 → 34.11 (-2.6%) |

### Node timer dispatch

| Workload | Elapsed ms | Child Mcycles |
| --- | ---: | ---: |
| 0 sleeping timers | 195.11 → 194.82 (-0.2%) | 627.01 → 628.06 (+0.2%) |
| 1000 sleeping timers | 267.68 → 191.96 (-28.3%) | 991.52 → 620.07 (-37.5%) |
| 10000 sleeping timers | 1,230.97 → 198.47 (-83.9%) | 4,363.70 → 627.27 (-85.6%) |

### Lua timers

| Workload | Measurement |
| --- | ---: |
| setup ms | 16.00 → 16.00 (+0.0%) |
| cancel ms | 3.00 → 3.00 (+0.0%) |
| sleeping Mcycles | 108.68 → 110.77 (+1.9%) |
| empty Mcycles | 105.58 → 105.87 (+0.3%) |
| active Mcycles | 1,878.70 → 1,813.87 (-3.5%) |

### Lua controls in isolated processes

| Workload | ms per standard batch | ms per extended batch |
| --- | ---: | ---: |
| arithmetic | 0.0659 → 0.0612 (-7.1%) | 0.0775 → 0.0717 (-7.5%) |
| simulation | 1.2355 → 1.1549 (-6.5%) | 1.2414 → 1.1562 (-6.9%) |
| named | 0.7716 → 0.7667 (-0.6%) | 15.2782 → 14.9463 (-2.2%) |
| hashed | 0.9043 → 0.8804 (-2.6%) | 17.9328 → 17.3674 (-3.2%) |

### HTTP and connection controls

| Workload | Requests/s | p95 ms |
| --- | ---: | ---: |
| keep alive/1 | 4,239 → 4,235 (-0.1%) | 0.188 → 0.189 (+0.5%) |
| keep alive/8 | 8,233 → 8,240 (+0.1%) | 1.891 → 1.857 (-1.8%) |
| keep alive/32 | 7,671 → 7,577 (-1.2%) | 8.460 → 8.531 (+0.8%) |
| new tcp/1 | 121 → 120 (-0.6%) | 16.090 → 16.067 (-0.1%) |
| new tcp/8 | 4,380 → 4,345 (-0.8%) | 2.511 → 2.418 (-3.7%) |
| new tcp/32 | 4,410 → 4,397 (-0.3%) | 11.206 → 11.320 (+1.0%) |
| established 1-keep | 6,552 → 6,644 (+1.4%) | 0.182 → 0.181 (-0.4%) |
| established 8-keep | 7,538 → 7,610 (+1.0%) | 2.157 → 2.094 (-2.9%) |
| established 32-keep | 7,138 → 7,292 (+2.2%) | 8.789 → 8.791 (+0.0%) |
| repeat new tcp/8/40 | 4,080 → 4,339 (+6.3%) | 2.397 → 2.553 (+6.5%) |
| repeat new tcp/8/200 | 4,317 → 4,477 (+3.7%) | 2.499 → 2.503 (+0.2%) |

### Lua workloads from the paired HTTP suite

| Workload | ms per batch |
| --- | ---: |
| arithmetic | 0.1003 → 0.1192 (+18.9%) |
| hash | 2.1638 → 2.1351 (-1.3%) |
| convar | 7.0137 → 7.0268 (+0.2%) |
| state | 2.0364 → 2.1294 (+4.6%) |
| simulation | 1.2715 → 1.1793 (-7.3%) |
| named | 0.7764 → 0.7496 (-3.4%) |
| hashed | 0.9185 → 0.8718 (-5.1%) |
| registry | 20.5575 → 22.2339 (+8.2%) |
| kvp | 4.0685 → 4.2310 (+4.0%) |
| kvpmutation | 12.8802 → 13.7462 (+6.7%) |
| kvpscan | 3.4359 → 3.6502 (+6.2%) |
| files | 309.6699 → 324.5907 (+4.8%) |
| password | 306.9708 → 308.7898 (+0.6%) |

### Isolated resource and storage workloads

| Workload | ms per batch |
| --- | ---: |
| state | 2.0743 → 2.0461 (-1.4%) |
| registry | 19.4554 → 20.6324 (+6.0%) |
| kvp | 3.9864 → 4.1196 (+3.3%) |
| kvpmutation | 13.0270 → 13.1612 (+1.0%) |
| kvpscan | 3.4580 → 3.5877 (+3.8%) |
| files | 303.0843 → 308.0994 (+1.7%) |

### Stream startup and downloads

| Workload | First ready ms | Warm ready ms | Warm download ms | Warm peak MiB |
| --- | ---: | ---: | ---: | ---: |
| 1 file, 4 MiB | 110.44 → 110.95 (+0.5%) | 111.53 → 104.16 (-6.6%) | 3.85 → 4.16 (+8.1%) | 16.08 → 15.60 (-3.0%) |
| 256 files, 4 MiB | 168.64 → 172.27 (+2.2%) | 166.57 → 150.27 (-9.8%) | 42.83 → 45.47 (+6.2%) | 16.47 → 15.91 (-3.4%) |
| 512 files, 4 MiB | 156.78 → 154.55 (-1.4%) | 117.56 → 111.52 (-5.1%) | 84.50 → 86.69 (+2.6%) | 17.01 → 16.28 (-4.3%) |
| 1024 files, 4 MiB | 192.88 → 186.54 (-3.3%) | 119.18 → 129.63 (+8.8%) | 158.63 → 153.80 (-3.0%) | 17.40 → 16.68 (-4.1%) |
| 1024 files, 31 MiB | 701.30 → 715.82 (+2.1%) | 160.73 → 141.42 (-12.0%) | 176.19 → 177.71 (+0.9%) | 45.07 → 43.76 (-2.9%) |
| 1024 files, 32 MiB | 586.92 → 694.20 (+18.3%) | 106.93 → 123.70 (+15.7%) | 175.91 → 168.29 (-4.3%) | 13.21 → 12.46 (-5.7%) |

### Independent package driver

| Workload | Elapsed ms |
| --- | ---: |
| Configuration | 0.254 → 0.233 (-8.2%) |
| Four distinct downloads | 68.356 → 60.572 (-11.4%) |

### Trial ranges and tail latency

Ranges below are the lowest and highest trial values for each executable. Configuration and pack rows use each server's median. The p99 rows are medians of the per-trial latencies reported on established connections.

| Measurement | Baseline | Candidate |
| --- | ---: | ---: |
| direct512 ready ms | 291.943–318.067 | 234.539–249.696 |
| vm128 ready ms | 541.577–601.506 | 521.413–556.000 |
| 4,096 entries ms | 0.455–0.508 | 0.292–0.316 |
| One file, eight copies ms | 117.162–152.973 | 116.777–146.669 |
| Node, 10,000 sleeping timers ms | 1,183.417–1,243.618 | 192.250–205.526 |
| 1-keep requests/s | 5,474.000–6,758.000 | 5,497.000–7,043.000 |
| 1-keep p99 ms | 0.213 | 0.212 |
| 8-keep requests/s | 6,464.000–7,657.000 | 7,349.000–8,024.000 |
| 8-keep p99 ms | 2.828 | 2.812 |
| 32-keep requests/s | 6,204.000–7,528.000 | 6,561.000–7,677.000 |
| 32-keep p99 ms | 11.946 | 12.233 |

## Concurrent dev comparison, `369ed0e` to `f2a3fd9`

Both builds include the additional Lua bindings, classic host and vMenu worker. The optimized scheduler invalidates the shared wake time after polling the worker. A preliminary build reused a binary with the baseline SHA-256 digest. Those timings were discarded and both executable identities were verified before measuring again.

This comparison uses the same scripts with five pairs for profiled stages, two startup cases, both configurations and packed transfers. It uses three pairs for the busy Lua resource with eight Node or managed hosts and three active Lua timer pairs. The HTTP suite ran in one launch order with seven throughput samples and nine Lua batches per workload. The extended and isolated controls each use 12 alternating pairs. The two range verification runs again checked 64 files per build.

Warm packaging and both startup workloads improved again. Eight identical downloads saved 48 MiB of process reads. The repeated registry and KVP read controls remained slower. The eight-worker fresh TCP result fell 23.8% in this run, even as the eight-worker keep-alive median rose 2.3%. The final checks repeat the connection and registry workloads separately.

### Profiled stages

| Workload | Elapsed ms |
| --- | ---: |
| Manifest evaluation | 47.65 → 28.56 (-40.1%) |
| VM initialization | 11.63 → 10.60 (-8.9%) |
| Native registration | 328.31 → 304.00 (-7.4%) |
| Script loading | 65.67 → 58.17 (-11.4%) |
| Total profiled stages | 471.21 → 400.27 (-15.1%) |
| Warm packaging, 4,096 files | 41.44 → 35.53 (-14.2%) |

### Process start through status readiness

| Workload | Elapsed ms | Server Mcycles | Peak MiB |
| --- | ---: | ---: | ---: |
| direct512 | 310.79 → 233.45 (-24.9%) | 757.30 → 541.74 (-28.5%) | 13.28 → 12.82 (-3.5%) |
| vm128 | 575.94 → 564.76 (-1.9%) | 1,774.08 → 1,687.58 (-4.9%) | 83.59 → 82.10 (-1.8%) |

### Authenticated configuration

| Workload | Median ms | p95 ms | Server Mcycles per 250 |
| --- | ---: | ---: | ---: |
| 1,024 entries | 0.212 → 0.195 (-7.8%) | 0.282 → 0.288 (+2.2%) | 102.042 → 89.001 (-12.8%) |
| 4,096 entries | 0.521 → 0.311 (-40.3%) | 0.723 → 0.477 (-34.0%) | 404.284 → 185.634 (-54.1%) |

### Packed transfer groups

| Workload | Elapsed ms | Server Mcycles | Process reads MiB |
| --- | ---: | ---: | ---: |
| Single file | 31.93 → 26.43 (-17.2%) | 41.83 → 37.51 (-10.3%) | 16.00 → 16.00 (+0.0%) |
| Four different files | 82.33 → 68.30 (-17.0%) | 310.62 → 286.57 (-7.7%) | 64.00 → 64.00 (+0.0%) |
| Eight copies of one file | 138.73 → 125.24 (-9.7%) | 677.63 → 518.75 (-23.4%) | 128.00 → 80.00 (-37.5%) |

### Runtime CPU

| Workload | Measurement |
| --- | ---: |
| hosts8 Mcycles per second | 33.41 → 33.60 (+0.5%) |
| managed8 Mcycles per second | 34.23 → 32.42 (-5.3%) |
| Active Lua Mcycles | 1,800.14 → 1,764.85 (-2.0%) |

### HTTP controls

| Workload | Requests/s | p95 ms |
| --- | ---: | ---: |
| keep alive/1 | 4,044 → 4,274 (+5.7%) | 0.180 → 0.167 (-7.4%) |
| keep alive/8 | 8,628 → 8,831 (+2.3%) | 1.793 → 1.853 (+3.3%) |
| keep alive/32 | 7,856 → 8,285 (+5.5%) | 8.599 → 8.160 (-5.1%) |
| new tcp/1 | 113 → 114 (+0.4%) | 16.072 → 16.073 (+0.0%) |
| new tcp/8 | 4,581 → 3,492 (-23.8%) | 2.359 → 2.469 (+4.6%) |
| new tcp/32 | 4,620 → 4,564 (-1.2%) | 10.730 → 10.597 (-1.2%) |

### Lua controls

| Workload | ms per batch |
| --- | ---: |
| Paired arithmetic | 0.0799 → 0.0993 (+24.3%) |
| Paired hash | 2.2315 → 2.1790 (-2.4%) |
| Paired convar | 6.6502 → 7.0062 (+5.4%) |
| Paired state | 2.1738 → 2.0603 (-5.2%) |
| Paired simulation | 1.1283 → 1.2172 (+7.9%) |
| Paired named | 0.8664 → 0.7470 (-13.8%) |
| Paired hashed | 0.9347 → 0.8658 (-7.4%) |
| Paired registry | 20.3655 → 20.9979 (+3.1%) |
| Paired kvp | 4.0038 → 3.9316 (-1.8%) |
| Paired kvpmutation | 12.6488 → 12.5736 (-0.6%) |
| Paired kvpscan | 3.6663 → 3.6410 (-0.7%) |
| Paired files | 296.8376 → 295.6902 (-0.4%) |
| Paired password | 305.3104 → 304.7015 (-0.2%) |
| Extended arithmetic | 0.0739 → 0.0723 (-2.1%) |
| Extended simulation | 1.1574 → 1.2294 (+6.2%) |
| Extended named | 14.8994 → 14.8338 (-0.4%) |
| Extended hashed | 17.7033 → 17.4216 (-1.6%) |
| Isolated state | 2.0183 → 2.0696 (+2.5%) |
| Isolated registry | 19.6459 → 20.3734 (+3.7%) |
| Isolated kvp | 3.8567 → 4.0424 (+4.8%) |
| Isolated kvpmutation | 12.6692 → 12.7130 (+0.3%) |
| Isolated kvpscan | 3.4808 → 3.5884 (+3.1%) |
| Isolated files | 300.8843 → 299.7405 (-0.4%) |

## Combined dev check, `2710455` to `93b71f8`

This compares the original main build to the combined release on dev. It includes the intervening `369ed0e` and `520aa11` commits. This comparison therefore also reflects changes outside the optimization work. Managed hosts with queued callbacks stay eligible for dispatch. `GetResourceByFindIndex` skips scalar conversion for signed 32-bit Lua integers, returns a single nil for negative converted indices and keeps the original conversion for wide integers, floats, booleans and tables.

This run uses three alternating pairs for profiled stages, managed hosts (three seconds), configuration, transfers (three groups), 100 stop/start cycles, 512 fully dynamic manifests, 1,000 active Lua workers across 128 VMs and the Node timer control. The restart driver checks all 100 child loads. The distributed driver checks 200 resumptions for each worker. Its elapsed time includes the server tick interval. The startup repeat uses five warm pairs for direct512 and vm128. The 32 MiB case uses three cold and nine warm pairs with the candidate first, plus content verification after an edit. A second driver exercises 64 files with range requests. The regular and repeat TCP probes both check all 13 paired Lua checksums. The extended and isolated Lua controls each cover 12 pairs. The established HTTP test covers 16 trials. Given the single-file slowdown, the transfer repeat reverses launch order with seven pairs of seven groups.

Use the same paths and managed fixture as above. The three startup repeat cases call the existing `startup_scaling.compare` helper directly.

```powershell
python -B "$bench/runtime_paths.py" "$out/sanity.json" $a $b --rounds 3 --cases profile128 catalog managed8 largeconfig pack --seconds 3 --managed $managed --parallel-hosts --batches 3
python -B "$bench/rust_pair_benchmark.py" "$out/http.json" $a $b
python -B "$bench/http_stability.py" "$out/longlua.json" $a $b --lua-control --native-iterations 10000
python -B "$bench/http_stability.py" "$out/registry.json" $b $a --lua-control --lua-cases state registry kvp kvpmutation kvpscan
python -B -c "from pathlib import Path; import sys,json; sys.path.insert(0,'tools/benchmarks'); from startup_scaling import compare; out,a,b=map(Path,sys.argv[1:]); out.write_text(json.dumps({'direct512':compare([a,b],5,'direct512',count=512),'vm128':compare([a,b],5,'vm128',count=128,vms=128),'stream':compare([b,a],9,'stream1024_32',layout=(1024,32))}))" "$out/start.json" $a $b
python -B "$bench/rust_pair_benchmark.py" "$out/tcp.json" $b $a --tcp-control
python -B "$bench/stream_pack_benchmark.py" "$out/pack/resources" "$out/ranges.json" $a $b --resources probe000 --trials 3 --verify --ranges
python -B "$bench/runtime_paths.py" "$out/lifecycle.json" $a $b --rounds 3 --cases restart dynamic512 distributed node10000 --node-sources "$base/src/scripting/node.js" src/scripting/node.js
python -B "$bench/http_stability.py" "$out/warm.json" $a $b --established
python -B "$bench/runtime_paths.py" "$out/repeat.json" $b $a --rounds 7 --cases pack --batches 7
```

All 100 restarts completed and each distributed worker resumed the expected number of times. The restart case saved 8.6% of cycles but used 0.29 MiB more peak memory. The distributed scheduler used 2.6% fewer cycles with similar elapsed time. The 32 MiB warm startup gap narrowed to 0.3% while first startup remained 7.4% slower. Registry time changed by +0.7% in the main HTTP run, −1.4% in the connection repeat and +1.7% in isolation. Eight-worker fresh TCP throughput fell 1.5% in the regular test and rose 16.1% and 2.4% in the two repeated connection tests.

Three signals prompted another revision. All-dynamic discovery was 5.3% slower. KVP reads took 4.3% longer in isolation and 2.2% longer in the TCP repeat. The single-file transfer took 45.7% longer in the short test and 10.5% longer in the seven-pair repeat. Four different downloads changed direction between tests. Eight downloads of the same file saved 45 MiB of reads and 15.7% of server cycles in the repeat.

### Profiled stages and lifecycle

| Workload | Measurement |
| --- | ---: |
| Manifest evaluation ms | 41.95 → 29.07 (-30.7%) |
| Native registration ms | 316.88 → 293.70 (-7.3%) |
| Total profiled stages ms | 475.68 → 427.52 (-10.1%) |
| Warm packaging, 4,096 files ms | 40.45 → 36.78 (-9.1%) |
| Eight managed hosts, server Mcycles/s | 22.46 → 21.75 (-3.1%) |
| 100 restarts ms | 282.05 → 257.43 (-8.7%) |
| 100 restarts Mcycles | 1,011.97 → 924.67 (-8.6%) |
| 100 restarts peak MiB | 14.93 → 15.22 (+1.9%) |
| 200,000 resumes across 128 VMs ms | 6,224.38 → 6,221.19 (-0.1%) |
| 200,000 resumes across 128 VMs Mcycles | 2,194.97 → 2,138.16 (-2.6%) |
| 200,000 resumes across 128 VMs peak MiB | 85.42 → 84.43 (-1.2%) |
| 10,000 sleeping Node timers ms | 1,219.95 → 195.69 (-84.0%) |
| 10,000 sleeping Node timers Mcycles | 4,325.79 → 618.13 (-85.7%) |
| 512 dynamic manifests ready ms | 285.03 → 300.20 (+5.3%) |
| 512 dynamic manifests ready Mcycles | 733.96 → 766.35 (+4.4%) |
| 512 dynamic manifests peak MiB | 13.19 → 13.37 (+1.4%) |

### Configuration and packed transfers

| Workload | ms | Server Mcycles | Peak MiB |
| --- | ---: | ---: | ---: |
| 4,096 entries | 0.408 → 0.248 (-39.2%) | 317.679 → 137.946 (-56.6%) | 23.270 → 20.582 (-11.5%) |
| 4,096 entries p95 | 0.501 → 0.325 (-35.1%) | – | – |
| Single file | 28.18 → 41.06 (+45.7%) | 25.86 → 30.84 (+19.3%) | – |
| Four different files | 64.08 → 69.79 (+8.9%) | 221.14 → 223.61 (+1.1%) | – |
| Eight copies of one file | 111.23 → 95.92 (-13.8%) | 487.46 → 445.22 (-8.7%) | – |

The packed server's peak for all groups was 21.39 → 21.31 (-0.4%) MiB. Process reads for eight copies were 128.00 → 86.00 (-32.8%) MiB.

### Packed transfer repeat

| Workload | Elapsed ms | Server Mcycles | Process reads MiB |
| --- | ---: | ---: | ---: |
| Single file | 26.75 → 29.57 (+10.5%) | 26.78 → 27.37 (+2.2%) | 16.00 → 16.00 (+0.0%) |
| Four different files | 71.05 → 63.74 (-10.3%) | 228.68 → 226.05 (-1.1%) | 64.00 → 64.00 (+0.0%) |
| Eight copies of one file | 113.25 → 111.82 (-1.3%) | 519.24 → 437.68 (-15.7%) | 128.00 → 83.00 (-35.2%) |

### Startup repeat

| Workload | Elapsed ms | Server Mcycles | Peak MiB |
| --- | ---: | ---: | ---: |
| direct512 | 288.69 → 233.06 (-19.3%) | 721.10 → 545.78 (-24.3%) | 13.20 → 12.84 (-2.7%) |
| vm128 | 538.33 → 496.00 (-7.9%) | 1,585.58 → 1,477.62 (-6.8%) | 82.82 → 82.09 (-0.9%) |
| 32 MiB first | 535.03 → 574.73 (+7.4%) | 1,094.55 → 1,029.98 (-5.9%) | 14.56 → 14.12 (-3.1%) |
| 32 MiB warm | 107.66 → 107.99 (+0.3%) | 96.23 → 91.11 (-5.3%) | 13.21 → 12.67 (-4.1%) |

Warm downloads took 160.26 → 160.33 (+0.0%) ms for 1,024 files with a per-file p95 of 0.202 → 0.205 (+1.4%) ms.

### HTTP controls

| Workload | Requests/s | p95 ms | p99 ms |
| --- | ---: | ---: | ---: |
| keep alive/1 | 4,242 → 3,974 (-6.3%) | 0.170 → 0.184 (+8.6%) | – |
| keep alive/8 | 8,761 → 8,792 (+0.4%) | 1.821 → 1.837 (+0.9%) | – |
| keep alive/32 | 8,160 → 8,408 (+3.0%) | 8.243 → 8.084 (-1.9%) | – |
| new tcp/1 | 111 → 132 (+18.6%) | 16.061 → 15.989 (-0.4%) | – |
| new tcp/8 | 4,318 → 4,255 (-1.5%) | 2.280 → 2.148 (-5.8%) | – |
| new tcp/32 | 4,932 → 4,953 (+0.4%) | 9.566 → 9.937 (+3.9%) | – |
| new tcp/8/40 | 4,150 → 4,821 (+16.1%) | 2.327 → 2.284 (-1.9%) | – |
| new tcp/8/200 | 4,404 → 4,511 (+2.4%) | 2.415 → 2.453 (+1.6%) | – |
| established 1-keep | 6,705 → 6,714 (+0.1%) | 0.171 → 0.173 (+1.0%) | 0.208 → 0.207 (-0.6%) |
| established 8-keep | 7,968 → 7,973 (+0.1%) | 2.066 → 2.020 (-2.3%) | 2.725 → 2.672 (-1.9%) |
| established 32-keep | 7,872 → 7,735 (-1.7%) | 8.041 → 8.046 (+0.1%) | 11.196 → 11.385 (+1.7%) |

### Lua controls

| Workload | ms per batch |
| --- | ---: |
| Paired arithmetic | 0.0445 → 0.0633 (+42.2%) |
| Paired hash | 2.1880 → 2.1871 (-0.0%) |
| Paired convar | 6.8732 → 7.1370 (+3.8%) |
| Paired state | 2.0765 → 2.0690 (-0.4%) |
| Paired simulation | 1.2546 → 1.0606 (-15.5%) |
| Paired named | 0.7973 → 0.8592 (+7.8%) |
| Paired hashed | 0.9405 → 0.8996 (-4.3%) |
| Paired registry | 20.1951 → 20.3396 (+0.7%) |
| Paired kvp | 4.0106 → 4.1543 (+3.6%) |
| Paired kvpmutation | 12.7285 → 12.6575 (-0.6%) |
| Paired kvpscan | 3.3926 → 3.4705 (+2.3%) |
| Paired files | 288.3900 → 287.3303 (-0.4%) |
| Paired password | 304.8190 → 305.0807 (+0.1%) |
| Extended arithmetic | 0.0535 → 0.0569 (+6.4%) |
| Extended simulation | 1.2504 → 1.0833 (-13.4%) |
| Extended named | 14.9679 → 14.7560 (-1.4%) |
| Extended hashed | 17.6701 → 17.3302 (-1.9%) |
| Isolated state | 2.0728 → 2.0894 (+0.8%) |
| Isolated registry | 18.8796 → 19.2064 (+1.7%) |
| Isolated kvp | 3.9173 → 4.0850 (+4.3%) |
| Isolated kvpmutation | 12.7233 → 12.7366 (+0.1%) |
| Isolated kvpscan | 3.4080 → 3.4926 (+2.5%) |
| TCP repeat named | 0.9423 → 0.8123 (-13.8%) |
| TCP repeat hashed | 0.8894 → 0.8909 (+0.2%) |
| TCP repeat registry | 20.2852 → 20.0017 (-1.4%) |
| TCP repeat kvp | 4.0392 → 4.1282 (+2.2%) |

## Numeric and manifest follow-up, `2710455` to `1b29ac4`

A failed literal fingerprint already identifies a dynamic manifest. Discovery now uses that result to skip a second parse and the temporary metadata it could allocate. The KVP reader decodes exact one-byte MessagePack fixints and five-byte float32 values directly. Other encodings and malformed values still use the existing decoder. Tests cover the integer boundaries, floating-point bit patterns including signed zero and NaN, truncated values and the dynamic manifest fallback.

This intermediate release uses the same direct512 and vm128 startup probes with five warm pairs, seven dynamic pairs, three configuration and transfer pairs (five groups each), and one HTTP run. The isolated control alternates the prior combined release, this candidate and the original main release over 12 rounds. The additional extended run compares only main and this candidate at 10,000 native iterations. Each comparison checks the workload checksums across all included builds.

The isolated KVP read batch improved by 6.2% against `93b71f8` and 4.2% against main. Scans remained 2.1% slower than main in that control. The dynamic startup difference fell to 2.0% and the all-literal case improved by 21.1%. Single-worker HTTP throughput fell 43.9% in this run while the eight-worker fresh TCP result rose 36.9%. Neither direction was consistent across the other builds. All values below are retained, including the outliers.

### Discovery and startup

| Workload | Elapsed ms | Server Mcycles | Peak MiB |
| --- | ---: | ---: | ---: |
| direct512 | 292.17 → 230.61 (-21.1%) | 731.19 → 521.02 (-28.7%) | 13.11 → 12.71 (-3.1%) |
| vm128 | 529.47 → 490.97 (-7.3%) | 1,546.75 → 1,467.96 (-5.1%) | 82.80 → 82.05 (-0.9%) |
| 512 dynamic manifests | 295.02 → 300.95 (+2.0%) | 733.44 → 742.38 (+1.2%) | 13.26 → 13.29 (+0.2%) |

### Configuration and packed transfers

| Workload | Elapsed ms | Server Mcycles | Process reads MiB |
| --- | ---: | ---: | ---: |
| 4,096 entries | 0.454 → 0.251 (-44.8%) | 355.88 → 140.47 (-60.5%) | – |
| 4,096 entries p95 | 0.570 → 0.332 (-41.8%) | – | – |
| Single file | 33.66 → 26.46 (-21.4%) | 29.92 → 27.35 (-8.6%) | 16.00 → 16.00 (+0.0%) |
| Four different files | 68.30 → 76.88 (+12.6%) | 223.40 → 207.45 (-7.1%) | 64.00 → 64.00 (+0.0%) |
| Eight copies of one file | 109.16 → 108.92 (-0.2%) | 516.55 → 430.95 (-16.6%) | 128.00 → 83.00 (-35.2%) |

### HTTP controls

| Workload | Requests/s | p95 ms |
| --- | ---: | ---: |
| keep alive/1 | 7,361 → 4,133 (-43.9%) | 0.173 → 0.180 (+4.1%) |
| keep alive/8 | 9,012 → 8,992 (-0.2%) | 1.795 → 1.788 (-0.4%) |
| keep alive/32 | 8,215 → 8,513 (+3.6%) | 7.712 → 7.967 (+3.3%) |
| new tcp/1 | 124 → 128 (+3.2%) | 15.953 → 15.975 (+0.1%) |
| new tcp/8 | 3,629 → 4,967 (+36.9%) | 2.335 → 2.237 (-4.2%) |
| new tcp/32 | 5,038 → 5,073 (+0.7%) | 9.580 → 9.745 (+1.7%) |

### Lua batches

| Workload | Paired ms | Isolated ms | Isolated vs 93b71f8 ms | Extended ms |
| --- | ---: | ---: | ---: | ---: |
| arithmetic | 0.0916 → 0.0730 (-20.3%) | – | – | 0.0484 → 0.0567 (+17.3%) |
| hash | 2.1078 → 2.0784 (-1.4%) | – | – | – |
| convar | 6.9015 → 6.5121 (-5.6%) | – | – | – |
| state | 2.0584 → 2.0164 (-2.0%) | 2.0639 → 2.0156 (-2.3%) | 2.1259 → 2.0156 (-5.2%) | – |
| simulation | 1.2492 → 1.1312 (-9.4%) | 1.2497 → 1.1155 (-10.7%) | 1.0793 → 1.1155 (+3.4%) | 1.2717 → 1.1381 (-10.5%) |
| named | 0.7859 → 0.7511 (-4.4%) | 0.7635 → 0.7528 (-1.4%) | 0.7747 → 0.7528 (-2.8%) | 15.1017 → 14.4868 (-4.1%) |
| hashed | 0.9188 → 0.8594 (-6.5%) | 0.9040 → 0.8534 (-5.6%) | 0.8962 → 0.8534 (-4.8%) | 17.4924 → 16.7382 (-4.3%) |
| registry | 20.2273 → 19.8416 (-1.9%) | 19.0314 → 19.2653 (+1.2%) | 19.4487 → 19.2653 (-0.9%) | – |
| kvp | 4.0091 → 3.8380 (-4.3%) | 4.0280 → 3.8578 (-4.2%) | 4.1126 → 3.8578 (-6.2%) | – |
| kvpmutation | 12.7702 → 12.4285 (-2.7%) | 12.5939 → 12.6652 (+0.6%) | 12.8225 → 12.6652 (-1.2%) | – |
| kvpscan | 3.4342 → 3.5116 (+2.3%) | 3.4147 → 3.4874 (+2.1%) | 3.4364 → 3.4874 (+1.5%) | – |
| files | 288.4892 → 288.9369 (+0.2%) | – | – | – |
| password | 305.1793 → 305.5608 (+0.1%) | – | – | – |

## Active-reader check, `2710455` to `0bfca87`

This revision counts active response bodies per pack. A lone reader skips the in-flight map and mutex. A second reader enables sharing on subsequent eligible chunks. The count is a performance hint only. The test holds a read in flight, checks that a lone reader creates no entry, drops concurrent response bodies and checks that the count returns to zero and the remaining reads complete.

The comparison uses seven alternating pairs with seven transfer groups per server. Both configuration and fully dynamic discovery also use seven pairs. The startup probes use five warm pairs after priming, with three cold pairs for the 32 MiB case. The range run verifies all 64 files per build. The isolated Lua control uses 12 pairs with 10,000 iterations for named and hashed native batches. The paired HTTP and Lua driver uses the usual seven throughput trials and nine batches for every Lua workload. The last three HTTP rows measure 16 trials on established connections.

```powershell
python -B "$bench/runtime_paths.py" "$out/paths.json" $b $a --rounds 7 --cases pack largeconfig dynamic512 --batches 7
python -B "$bench/http_stability.py" "$out/isolated.json" $b $a --lua-control --lua-cases state registry kvp kvpmutation kvpscan named hashed simulation --native-iterations 10000
python -B "$bench/rust_pair_benchmark.py" "$out/http.json" $a $b
python -B -c "from pathlib import Path; import sys,json; sys.path.insert(0,'tools/benchmarks'); from startup_scaling import compare; out,a,b=map(Path,sys.argv[1:]); out.write_text(json.dumps({'direct512':compare([a,b],5,'direct512',count=512),'vm128':compare([a,b],5,'vm128',count=128,vms=128),'stream':compare([b,a],5,'stream1024_32',layout=(1024,32))}))" "$out/ready.json" $a $b
python -B "$bench/stream_pack_benchmark.py" "$out/pack/resources" "$out/ranges.json" $a $b --resources probe000 --trials 3 --verify --ranges
python -B "$bench/http_stability.py" "$out/warm.json" $a $b --established
```

### Discovery and startup

| Workload | Elapsed ms | Server Mcycles | Peak MiB |
| --- | ---: | ---: | ---: |
| direct512 | 312.25 → 228.85 (-26.7%) | 781.21 → 532.34 (-31.9%) | 13.21 → 12.80 (-3.1%) |
| vm128 | 541.70 → 503.41 (-7.1%) | 1,653.15 → 1,516.16 (-8.3%) | 82.93 → 82.18 (-0.9%) |
| 32 MiB first | 262.68 → 241.50 (-8.1%) | 1,148.69 → 1,161.56 (+1.1%) | 14.59 → 14.12 (-3.3%) |
| 32 MiB warm | 108.06 → 107.20 (-0.8%) | 102.96 → 96.86 (-5.9%) | 13.25 → 12.60 (-4.9%) |
| 512 dynamic manifests | 302.91 → 314.01 (+3.7%) | 775.65 → 792.85 (+2.2%) | 13.21 → 13.39 (+1.4%) |

### Configuration and packed transfers

| Workload | Elapsed ms | Server Mcycles | Process reads MiB |
| --- | ---: | ---: | ---: |
| 4,096 entries | 0.515 → 0.335 (-34.9%) | 419.84 → 202.44 (-51.8%) | – |
| 4,096 entries p95 | 0.690 → 0.456 (-33.9%) | – | – |
| Single file | 23.63 → 31.03 (+31.3%) | 28.35 → 35.24 (+24.3%) | 16.00 → 16.00 (+0.0%) |
| Four different files | 63.20 → 65.52 (+3.7%) | 231.15 → 274.08 (+18.6%) | 64.00 → 64.00 (+0.0%) |
| Eight copies of one file | 118.33 → 117.19 (-1.0%) | 564.16 → 512.88 (-9.1%) | 128.00 → 84.00 (-34.4%) |

### HTTP controls

| Workload | Requests/s | p95 ms |
| --- | ---: | ---: |
| keep alive/1 | 4,495 → 5,567 (+23.8%) | 0.217 → 0.223 (+2.5%) |
| keep alive/8 | 7,213 → 7,283 (+1.0%) | 2.059 → 2.067 (+0.3%) |
| keep alive/32 | 6,954 → 6,982 (+0.4%) | 9.343 → 9.210 (-1.4%) |
| new tcp/1 | 727 → 616 (-15.3%) | 12.877 → 14.612 (+13.5%) |
| new tcp/8 | 4,245 → 4,228 (-0.4%) | 2.649 → 2.689 (+1.5%) |
| new tcp/32 | 4,063 → 4,215 (+3.7%) | 11.701 → 11.852 (+1.3%) |
| established 1-keep | 7,049 → 7,099 (+0.7%) | 0.183 → 0.182 (-0.7%) |
| established 8-keep | 8,042 → 7,875 (-2.1%) | 2.039 → 2.021 (-0.9%) |
| established 32-keep | 7,788 → 7,880 (+1.2%) | 8.049 → 8.090 (+0.5%) |

### Lua batches

| Workload | Paired ms | Isolated ms |
| --- | ---: | ---: |
| arithmetic | 0.1063 → 0.0819 (-23.0%) | – |
| hash | 2.8860 → 2.2129 (-23.3%) | – |
| convar | 9.7052 → 6.6318 (-31.7%) | – |
| state | 3.2183 → 2.1437 (-33.4%) | 2.0900 → 2.1437 (+2.6%) |
| simulation | 1.9572 → 1.1035 (-43.6%) | 1.3070 → 1.1518 (-11.9%) |
| named | 0.9851 → 0.7766 (-21.2%) | 15.2027 → 14.9487 (-1.7%) |
| hashed | 1.6027 → 0.9146 (-42.9%) | 17.7743 → 17.7104 (-0.4%) |
| registry | 24.4190 → 20.1170 (-17.6%) | 19.2671 → 19.6275 (+1.9%) |
| kvp | 4.0296 → 3.9736 (-1.4%) | 4.0337 → 4.1763 (+3.5%) |
| kvpmutation | 14.7746 → 12.8615 (-12.9%) | 12.8053 → 13.2271 (+3.3%) |
| kvpscan | 3.7164 → 3.5303 (-5.0%) | 3.4809 → 3.5659 (+2.4%) |
| files | 303.6226 → 296.6498 (-2.3%) | – |
| password | 310.5375 → 305.3008 (-1.7%) | – |

In this comparison, direct discovery with 512 simple manifests used 31.9% fewer cycles and reached readiness 26.7% sooner. All-dynamic discovery was 3.7% slower. At the 32 MiB threshold both cold and warm startup medians improved, although the cold run used 1.1% more cycles. The 4,096-entry response needed 51.8% fewer cycles for 250 requests. Single-file and distinct-file transfers still took longer. Both the single-connection TCP result and short Lua batches varied substantially with launch order and system load. The isolated native batches improved by 1.7% and 0.4%, much less than in the paired run. Registry and KVP controls remained slower in isolation.

### Transfer control

Run `python -B tools/benchmarks/runtime_paths.py "$out/warmpack.json" $a $b --cases warmpack --rounds 40` separately with each candidate. Both servers run together. The driver creates eight HTTP connections per server and one pool of eight client threads before timing. Each server gets one warm-up group. Each timed group measures a single file, four different files and eight copies of one file in sequence. Server order alternates across 40 pairs. The driver checks that the original sockets stay open and validates every downloaded body against its SHA-1 after timing. This excludes connection setup and thread creation. It still includes loopback transfer, scheduling and client buffering.

The two comparisons ran at different times. Their main baselines also differed considerably, so comparing the two candidate medians directly would be misleading. Eight identical downloads improved in both runs. One file and four distinct files were slower in both.

### Pack transfers on established connections

| Workload | Elapsed ms | Server Mcycles | Process reads MiB |
| --- | ---: | ---: | ---: |
| 1b29ac4 Single file | 15.29 → 25.90 (+69.3%) | 30.37 → 27.78 (-8.6%) | 16.00 → 16.00 (+0.0%) |
| 1b29ac4 Four different files | 59.23 → 63.91 (+7.9%) | 223.09 → 228.02 (+2.2%) | 64.00 → 64.00 (+0.0%) |
| 1b29ac4 Eight copies of one file | 109.12 → 102.84 (-5.8%) | 568.56 → 503.02 (-11.5%) | 128.00 → 82.00 (-35.9%) |
| 0bfca87 Single file | 28.78 → 37.57 (+30.5%) | 37.46 → 40.27 (+7.5%) | 16.00 → 16.00 (+0.0%) |
| 0bfca87 Four different files | 63.86 → 67.42 (+5.6%) | 272.37 → 263.48 (-3.3%) | 64.00 → 64.00 (+0.0%) |
| 0bfca87 Eight copies of one file | 122.21 → 117.56 (-3.8%) | 663.07 → 516.81 (-22.1%) | 128.00 → 79.00 (-38.3%) |

## Dev baseline without the optimization commits, `520aa11` to `0bfca87`

Both executables include the same concurrent development work. The baseline uses a clean release build of `520aa11`. The control starts the candidate first for 40 warm transfer pairs. It starts the baseline first for seven dynamic, pack and configuration pairs (five groups), 12 isolated Lua pairs and five warm startup pairs. The HTTP driver starts the candidate first. This comparison checks the effect of the eight changes without attributing the other dev commits to them.

The dynamic startup median improved 3.3% on this baseline. Single-file transfer time was still higher both with new connections and on open sockets. The change to skip locking on individual chunks had not removed the difference. Eight identical downloads improved even when four different files did not.

### Discovery and startup

| Workload | Elapsed ms | Server Mcycles | Peak MiB |
| --- | ---: | ---: | ---: |
| direct512 | 301.91 → 247.49 (-18.0%) | 769.67 → 589.16 (-23.5%) | 13.45 → 12.78 (-4.9%) |
| vm128 | 556.07 → 527.16 (-5.2%) | 1,693.85 → 1,550.76 (-8.4%) | 83.80 → 82.16 (-2.0%) |
| 512 dynamic manifests | 304.22 → 294.08 (-3.3%) | 762.47 → 758.19 (-0.6%) | 13.45 → 13.40 (-0.4%) |

### Configuration and packed transfers

| Workload | Elapsed ms | Server Mcycles | Process reads MiB |
| --- | ---: | ---: | ---: |
| 4,096 entries | 0.506 → 0.326 (-35.6%) | 414.16 → 190.26 (-54.1%) | – |
| 4,096 entries p95 | 0.656 → 0.418 (-36.3%) | – | – |
| Single file | 16.83 → 32.27 (+91.8%) | 26.92 → 30.05 (+11.6%) | 16.00 → 16.00 (+0.0%) |
| Four different files | 56.19 → 59.72 (+6.3%) | 223.22 → 219.75 (-1.6%) | 64.00 → 64.00 (+0.0%) |
| Eight copies of one file | 112.48 → 108.26 (-3.8%) | 521.67 → 423.64 (-18.8%) | 128.00 → 84.00 (-34.4%) |

### HTTP controls

| Workload | Requests/s | p95 ms |
| --- | ---: | ---: |
| keep alive/1 | 5,604 → 5,538 (-1.2%) | 0.221 → 0.218 (-1.3%) |
| keep alive/8 | 7,257 → 7,219 (-0.5%) | 2.077 → 2.012 (-3.1%) |
| keep alive/32 | 6,964 → 6,727 (-3.4%) | 9.461 → 9.906 (+4.7%) |
| new tcp/1 | 725 → 582 (-19.7%) | 14.631 → 15.197 (+3.9%) |
| new tcp/8 | 4,268 → 4,300 (+0.8%) | 2.661 → 2.570 (-3.4%) |
| new tcp/32 | 4,262 → 4,248 (-0.3%) | 11.461 → 11.434 (-0.2%) |

### Lua batches

| Workload | Paired ms | Isolated ms |
| --- | ---: | ---: |
| arithmetic | 0.1012 → 0.1261 (+24.6%) | – |
| hash | 2.3761 → 2.3740 (-0.1%) | – |
| convar | 6.9078 → 6.8416 (-1.0%) | – |
| state | 2.1307 → 2.1444 (+0.6%) | 2.2565 → 2.2883 (+1.4%) |
| simulation | 1.1727 → 1.0872 (-7.3%) | 1.3136 → 1.1944 (-9.1%) |
| named | 0.8788 → 0.9492 (+8.0%) | 15.5511 → 15.1148 (-2.8%) |
| hashed | 0.9548 → 1.1068 (+15.9%) | 18.3997 → 18.1266 (-1.5%) |
| registry | 20.5739 → 20.4178 (-0.8%) | 19.9044 → 19.9262 (+0.1%) |
| kvp | 4.0591 → 3.9997 (-1.5%) | 4.1745 → 4.1074 (-1.6%) |
| kvpmutation | 12.8286 → 12.6693 (-1.2%) | 13.0933 → 12.9341 (-1.2%) |
| kvpscan | 3.4658 → 3.7175 (+7.3%) | 3.5851 → 3.7184 (+3.7%) |
| files | 314.9970 → 308.8375 (-2.0%) | – |
| password | 305.9056 → 307.7365 (+0.6%) | – |

### Pack transfers on established connections

| Workload | Elapsed ms | Server Mcycles | Process reads MiB |
| --- | ---: | ---: | ---: |
| Single file | 16.59 → 27.30 (+64.6%) | 29.27 → 32.43 (+10.8%) | 16.00 → 16.00 (+0.0%) |
| Four different files | 60.21 → 62.09 (+3.1%) | 216.99 → 230.48 (+6.2%) | 64.00 → 64.00 (+0.0%) |
| Eight copies of one file | 112.62 → 105.36 (-6.4%) | 559.24 → 479.86 (-14.2%) | 128.00 → 81.50 (-36.3%) |

## Direct pack reads, `b11d758`

A request now reserves the exact offset and size in its pack once. The first request for that region uses the original direct blocking read loop and reuses its buffer. While that request is active, duplicates can join one another's in-flight chunk reads. The first reader stays independent, so two requests alone do not share data. Distinct file extents and distinct ranges stay on the direct path. Each pack tracks at most 128 direct regions and bypasses tracking on overflow or below 64 KiB. Dropping the response releases its reservation, including after a cancelled transfer.

For this release, repeat the commands for `0bfca87` through the range check, using the new executable as `$b`. Also repeat the 40-pair transfer control with `$a $b` and again with `$b "$out/dev.exe"` where `dev.exe` is the release build from `520aa11`. In the data, these are `warmpack` and `devpack`. The remaining tables compare against main.

The established-connection single-file gap fell to 5.0% versus main and 3.2% versus the prior dev build. In the 40 pairs with main, each executable won 20. The candidate used 4.1% fewer server cycles for this workload. With new connections the median time was still 15.9% higher. With eight identical downloads the established-connection median improved by 10.6% and CPU cycles by 22.1% against main. The 128-VM run and all-dynamic discovery each took 1.8% longer in this round. The KVP scan was 9.8% slower in the paired suite and 10.9% slower in isolation, motivating the final handle conversion change.

### Discovery and startup

| Workload | Elapsed ms | Server Mcycles | Peak MiB |
| --- | ---: | ---: | ---: |
| direct512 | 304.64 → 245.18 (-19.5%) | 758.64 → 584.79 (-22.9%) | 13.18 → 12.64 (-4.1%) |
| vm128 | 543.14 → 553.06 (+1.8%) | 1,653.21 → 1,688.31 (+2.1%) | 82.77 → 82.02 (-0.9%) |
| 32 MiB first | 537.41 → 559.73 (+4.2%) | 1,081.24 → 1,081.84 (+0.1%) | 14.54 → 14.07 (-3.2%) |
| 32 MiB warm | 126.70 → 109.61 (-13.5%) | 101.74 → 96.34 (-5.3%) | 13.21 → 12.44 (-5.8%) |
| 512 dynamic manifests | 304.74 → 310.27 (+1.8%) | 805.94 → 771.90 (-4.2%) | 13.21 → 13.23 (+0.1%) |

### Configuration and packed transfers

| Workload | Elapsed ms | Server Mcycles | Process reads MiB |
| --- | ---: | ---: | ---: |
| 4,096 entries | 0.514 → 0.325 (-36.8%) | 414.80 → 192.54 (-53.6%) | – |
| 4,096 entries p95 | 0.677 → 0.437 (-35.5%) | – | – |
| Single file | 26.82 → 31.07 (+15.9%) | 32.99 → 33.83 (+2.5%) | 16.00 → 16.00 (+0.0%) |
| Four different files | 62.24 → 63.65 (+2.3%) | 234.27 → 242.39 (+3.5%) | 64.00 → 64.00 (+0.0%) |
| Eight copies of one file | 119.37 → 117.61 (-1.5%) | 561.90 → 488.69 (-13.0%) | 128.00 → 92.00 (-28.1%) |

### HTTP controls

| Workload | Requests/s | p95 ms |
| --- | ---: | ---: |
| keep alive/1 | 5,340 → 5,589 (+4.7%) | 0.220 → 0.215 (-2.0%) |
| keep alive/8 | 7,253 → 7,213 (-0.5%) | 2.122 → 2.186 (+3.0%) |
| keep alive/32 | 6,728 → 6,850 (+1.8%) | 9.401 → 9.413 (+0.1%) |
| new tcp/1 | 555 → 648 (+16.9%) | 15.133 → 14.817 (-2.1%) |
| new tcp/8 | 4,262 → 4,257 (-0.1%) | 2.646 → 2.613 (-1.2%) |
| new tcp/32 | 4,211 → 4,180 (-0.7%) | 11.630 → 11.496 (-1.2%) |

### Lua batches

| Workload | Paired ms | Isolated ms |
| --- | ---: | ---: |
| arithmetic | 0.1192 → 0.0894 (-25.0%) | – |
| hash | 2.3457 → 2.1148 (-9.8%) | – |
| convar | 6.8973 → 7.0138 (+1.7%) | – |
| state | 2.0572 → 2.0909 (+1.6%) | 2.1639 → 2.1337 (-1.4%) |
| simulation | 1.2790 → 1.1139 (-12.9%) | 1.3357 → 1.1812 (-11.6%) |
| named | 0.9589 → 0.8855 (-7.7%) | 15.4366 → 14.9776 (-3.0%) |
| hashed | 1.1060 → 0.9496 (-14.1%) | 17.9116 → 18.4400 (+3.0%) |
| registry | 20.6036 → 19.8617 (-3.6%) | 19.6824 → 19.3346 (-1.8%) |
| kvp | 4.1820 → 3.9372 (-5.9%) | 4.1142 → 4.0473 (-1.6%) |
| kvpmutation | 12.9637 → 12.8977 (-0.5%) | 12.9231 → 12.9744 (+0.4%) |
| kvpscan | 3.5051 → 3.8499 (+9.8%) | 3.4863 → 3.8671 (+10.9%) |
| files | 319.7755 → 322.0368 (+0.7%) | – |
| password | 307.8699 → 309.7405 (+0.6%) | – |

### Repeated transfers on established connections

| Workload | Elapsed ms | Server Mcycles | Process reads MiB |
| --- | ---: | ---: | ---: |
| main baseline, Single file | 28.41 → 29.84 (+5.0%) | 35.52 → 34.07 (-4.1%) | 16.00 → 16.00 (+0.0%) |
| main baseline, Four different files | 64.47 → 63.10 (-2.1%) | 267.44 → 236.21 (-11.7%) | 64.00 → 64.00 (+0.0%) |
| main baseline, Eight copies of one file | 120.73 → 107.92 (-10.6%) | 650.29 → 506.80 (-22.1%) | 128.00 → 90.00 (-29.7%) |
| dev baseline, Single file | 24.88 → 25.68 (+3.2%) | 29.44 → 29.84 (+1.4%) | 16.00 → 16.00 (+0.0%) |
| dev baseline, Four different files | 58.79 → 61.58 (+4.7%) | 210.67 → 232.50 (+10.4%) | 64.00 → 64.00 (+0.0%) |
| dev baseline, Eight copies of one file | 112.37 → 107.81 (-4.1%) | 572.00 → 512.76 (-10.4%) | 128.00 → 89.50 (-30.1%) |

### Uncertainty in the 40-pair transfer controls

Each interval resamples 20 consecutive two-round blocks with replacement, preserving each pair of launch orders. For each of 5,000 draws the statistic is 100 × (candidate median / baseline median − 1). The endpoints use sorted zero-based indices 124 and 4874. The Python random generator starts at seed 38781 and draws 20 indices with randrange(20) per replicate in table order. These descriptive intervals do not account for longer load shifts or establish equivalence.

| Baseline and workload | Median change | 95% bootstrap interval | Faster pairs |
| --- | ---: | ---: | ---: |
| main, one file | +5.0% | -19.3% to +72.2% | 20/40 |
| main, four different files | -2.1% | -11.7% to +4.3% | 26/40 |
| main, eight copies | -10.6% | -16.6% to -5.4% | 33/40 |
| dev, one file | +3.2% | -29.6% to +75.6% | 21/40 |
| dev, four different files | +4.7% | -14.4% to +16.1% | 17/40 |
| dev, eight copies | -4.1% | -9.4% to +0.2% | 23/40 |

## Final dev build, `2710455` to `500383d`

The last change passes nonnegative signed 32-bit Lua integer handles directly to the existing KVP lookup. Other inputs keep the original scalar conversion, including wide integers and table metamethods. The tests check index wrapping, a single metamethod call, an out-of-range index and the exact return count at the end of enumeration.

The final run repeats the isolated Lua control, 40 established transfer pairs, five transfer and configuration pairs with five groups, five all-dynamic pairs, the paired HTTP suite, both startup controls, 32 MiB startup and the 64-file range check. The following commands replace the transfer and configuration commands used in the active-reader check. The last command repeats the dynamic workload in reverse order after a slower five-pair result. Use the same startup, isolated Lua, HTTP and range commands from that check.

```powershell
python -B "$bench/runtime_paths.py" "$out/warmpack.json" $b $a --cases warmpack --rounds 40
python -B "$bench/runtime_paths.py" "$out/paths.json" $a $b --rounds 5 --cases pack largeconfig dynamic512 --batches 5
python -B "$bench/runtime_paths.py" "$out/dynamic_repeat.json" $b $a --cases dynamic512 --rounds 16
```

The final KVP scan was 4.8% faster in the paired suite and 8.7% faster in isolation. All 13 Lua checksums matched. Repeated configuration responses and startup with simple manifests consistently took less time. The 16-pair repeat for dynamic manifests showed 2.0% higher elapsed time and essentially unchanged median cycles. The warm 32 MiB startup median rose 3.6%. At eight keep-alive workers both throughput and p95 improved slightly, while at 32 workers throughput fell 1.9% and p95 rose 3.2%. Single-worker new TCP throughput fell 15.0% despite a lower p95.

With eight copies and established connections, 30 of 40 pairs were faster. The server read 43 MiB less and used 14.9% fewer cycles. Single-file and distinct-file medians improved slightly, with higher cycle counts and wide intervals. With new connections four distinct files took 6.3% longer and eight identical files took 3.9% longer, even though the latter needed 16.3% fewer server cycles. The evidence supports workload-specific gains. It cannot certify regression-free performance.

### Discovery and startup

| Workload | Elapsed ms | Server Mcycles | Peak MiB |
| --- | ---: | ---: | ---: |
| direct512 | 347.87 → 292.53 (-15.9%) | 854.04 → 698.19 (-18.2%) | 13.20 → 12.65 (-4.2%) |
| vm128 | 560.55 → 533.10 (-4.9%) | 1,722.11 → 1,619.11 (-6.0%) | 82.85 → 82.07 (-0.9%) |
| 32 MiB first | 264.70 → 245.94 (-7.1%) | 1,165.93 → 1,218.97 (+4.5%) | 14.61 → 14.13 (-3.3%) |
| 32 MiB warm | 109.73 → 113.64 (+3.6%) | 102.28 → 97.48 (-4.7%) | 13.24 → 12.47 (-5.8%) |
| 512 dynamic manifests | 286.36 → 333.26 (+16.4%) | 741.65 → 839.82 (+13.2%) | 13.18 → 13.24 (+0.5%) |
| Dynamic repeat | 297.51 → 303.44 (+2.0%) | 772.39 → 772.53 (+0.0%) | 13.21 → 13.22 (+0.1%) |

### Configuration and packed transfers

| Workload | Elapsed ms | Server Mcycles | Process reads MiB |
| --- | ---: | ---: | ---: |
| 4,096 entries | 0.494 → 0.330 (-33.1%) | 400.73 → 194.58 (-51.4%) | – |
| 4,096 entries p95 | 0.640 → 0.449 (-29.8%) | – | – |
| Single file | 28.87 → 28.50 (-1.3%) | 29.51 → 32.86 (+11.3%) | 16.00 → 16.00 (+0.0%) |
| Four different files | 63.24 → 67.19 (+6.3%) | 237.35 → 226.53 (-4.6%) | 64.00 → 64.00 (+0.0%) |
| Eight copies of one file | 113.99 → 118.44 (+3.9%) | 566.01 → 473.88 (-16.3%) | 128.00 → 93.00 (-27.3%) |

### HTTP controls

| Workload | Requests/s | p95 ms |
| --- | ---: | ---: |
| keep alive/1 | 5,154 → 5,067 (-1.7%) | 0.221 → 0.225 (+1.9%) |
| keep alive/8 | 6,831 → 6,924 (+1.4%) | 2.247 → 2.241 (-0.3%) |
| keep alive/32 | 6,970 → 6,839 (-1.9%) | 9.231 → 9.528 (+3.2%) |
| new tcp/1 | 653 → 555 (-15.0%) | 15.310 → 15.133 (-1.2%) |
| new tcp/8 | 4,150 → 4,117 (-0.8%) | 2.793 → 2.732 (-2.2%) |
| new tcp/32 | 4,067 → 4,053 (-0.4%) | 12.086 → 11.870 (-1.8%) |

### Lua batches

| Workload | Paired ms | Isolated ms |
| --- | ---: | ---: |
| arithmetic | 0.1306 → 0.1030 (-21.1%) | – |
| hash | 2.3721 → 2.2320 (-5.9%) | – |
| convar | 7.2450 → 7.1538 (-1.3%) | – |
| state | 2.2907 → 2.0499 (-10.5%) | 2.2466 → 2.1277 (-5.3%) |
| simulation | 1.4928 → 1.1811 (-20.9%) | 1.4903 → 1.1902 (-20.1%) |
| named | 0.9744 → 0.8835 (-9.3%) | 15.6971 → 14.9296 (-4.9%) |
| hashed | 1.0017 → 0.9980 (-0.4%) | 18.1658 → 18.2034 (+0.2%) |
| registry | 20.3084 → 20.2186 (-0.4%) | 19.7799 → 19.4720 (-1.6%) |
| kvp | 4.3179 → 4.0233 (-6.8%) | 4.1978 → 4.0019 (-4.7%) |
| kvpmutation | 13.0513 → 12.9968 (-0.4%) | 13.6867 → 13.0803 (-4.4%) |
| kvpscan | 3.4589 → 3.2923 (-4.8%) | 3.6814 → 3.3621 (-8.7%) |
| files | 314.1596 → 295.7781 (-5.9%) | – |
| password | 305.7891 → 305.8764 (+0.0%) | – |

### Repeated transfers on established connections

| Workload | Elapsed ms | Server Mcycles | Process reads MiB |
| --- | ---: | ---: | ---: |
| main baseline, Single file | 24.17 → 23.60 (-2.4%) | 33.71 → 35.77 (+6.1%) | 16.00 → 16.00 (+0.0%) |
| main baseline, Four different files | 67.49 → 65.72 (-2.6%) | 251.44 → 263.81 (+4.9%) | 64.00 → 64.00 (+0.0%) |
| main baseline, Eight copies of one file | 122.60 → 113.11 (-7.7%) | 658.88 → 560.68 (-14.9%) | 128.00 → 85.00 (-33.6%) |

### Uncertainty in the 40-pair transfer controls

Each interval resamples 20 consecutive two-round blocks with replacement, preserving each pair of launch orders. For each of 5,000 draws the statistic is 100 × (candidate median / baseline median − 1). The endpoints use sorted zero-based indices 124 and 4874. The Python random generator starts at seed 38781 and draws 20 indices with randrange(20) per replicate in table order. These descriptive intervals do not account for longer load shifts or establish equivalence.

| Baseline and workload | Median change | 95% bootstrap interval | Faster pairs |
| --- | ---: | ---: | ---: |
| main, one file | -2.4% | -30.4% to +43.4% | 18/40 |
| main, four different files | -2.6% | -10.0% to +10.3% | 19/40 |
| main, eight copies | -7.7% | -11.4% to -0.6% | 30/40 |

## Verification and limits

Both Windows workspace test suites passed, 542 tests each with 86 ignored by default. Separate runs passed eight Node host tests using Node 26.15.0, the synthetic vMenu bridge wakeup test with Node 22.23.3, the managed lifecycle test and the managed event and background work test. Formatting, workspace Clippy with warnings denied for the project, the Node event script and Ruff on the new driver passed. The Python suite passed 28 tests and skipped eight. The inventory verified 385 hashes, four aliases and 78 RPC entries. The local native smoke test produced all 63 values across six groups.

The host measurements exclude child cycles except for the separate Node timer experiment. No production vMenu installation, signed client traffic, remote network, packet loss, live movement acknowledgments, physical disk reads or Linux builds were measured. The local smoke test does not compare the results with stock FXServer. These workloads cannot establish zero regression for every server.

## Recorded samples

The data files include both commit IDs and release SHA-256 digests. Each top-level key except `builds` is the output of one benchmark driver, named after the output file in the commands above. The three-build isolated control uses `paired` for `93b71f8`. The timer driver labels its two executables `base` and `new`.

- [Main and initial candidate](observations/2026-12-15/runtime-6bf6389.json)
- [Concurrent dev comparison](observations/2026-12-15/runtime-f2a3fd9.json)
- [Main and combined dev](observations/2026-12-15/runtime-93b71f8.json)
- [Manifest and KVP follow-up](observations/2026-12-15/runtime-1b29ac4.json)
- [Active-reader comparison](observations/2026-12-15/runtime-0bfca87.json)
- [Dev control at 520aa11](observations/2026-12-15/runtime-dev-0bfca87.json)
- [Final direct reader](observations/2026-12-15/runtime-b11d758.json)
- [Final dev comparison](observations/2026-12-15/runtime-500383d.json)
