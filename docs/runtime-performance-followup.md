# Busy Lua threads, native calls and packed downloads

December 12, 2026 on Windows, Ryzen 5 5500, rustc 1.100.1 MSVC,
Python 3.12.14. Both release builds use the same source revision
(`b213b83`) with the changes in this patch applied to the second build.
The reference executable came from a Git archive of that revision.
These are local Rust comparisons over loopback. No game clients or
stock server participated. All tables show medians, baseline first.

| Executable | SHA-256 |
| --- | --- |
| Baseline | `545FD6C68803B57F4A89419538008133AFA0FC9DECC1D52CB369C8860B192163` |
| Updated | `00F8EF1A7B59F7C4239B984980564F38A03439CFB06EEAB8EDC515E4C17C57A9` |

## Scheduler

A thread that yields for zero milliseconds normally rejoins the next
tick in registration order. A deque handles these repeated wakes.
New timers, delayed wakes and out-of-order deadlines use the existing
ordered index. A tick with work in both queues sorts its combined
snapshot by sequence. A cancellation removes the entry by its original
ID. Removing a waiter from the middle of the deque can move a linear
number of entries. The cancellation workload below covers delayed
timers only.

Plain Lua threads yield one value through `Wait`. Reading that value
directly avoids building a result list on each wake. Adopted callbacks
keep their multiple results and completion handlers. Tests cover a
mixed tick with cancellation, repeated wakes and a delayed task.

| Timer workload | Baseline | Updated | Change |
| --- | ---: | ---: | ---: |
| Register 10,000 timers (7 trials), ms | 24.000 | 26.000 | +8.3% |
| Cancel 10,000 timers (7 trials), ms | 3.000 | 4.000 | +33.3% |
| 10,000 sleeping timers (5 trials), million cycles | 130.081 | 119.558 | -8.1% |
| No background timers (3 trials), million cycles | 130.014 | 129.216 | -0.6% |
| 1,000 active coroutines (3 trials), million cycles | 2130.584 | 1916.539 | -10.0% |

[Timer benchmark](../tools/timer_benchmark.py) alternates fresh processes.
Registration and reverse cancellation use the millisecond game timer.
After a 200 ms warm-up, an observer resumes 200 times and the busy
fixture verifies 200,000 background resumptions. Windows
`QueryProcessCycleTime` counts work across the whole server process,
including the observer. The figures do not measure machine CPU
utilization or frame latency.

All three busy pairs and all five sleeper pairs used fewer cycles
on the updated build. The median dropped by 10.0% and 8.1%
respectively. The empty control changed by just 0.6%. Registration
rose by 2 ms and cancellation rose by 1 ms, one timer unit.
These samples cover a synthetic workload in a single resource.

## Native calls

An exact lookup of the caller's own resource reads its live Lua state
slot. Typed string arguments can call the existing convar, metadata,
resource path and file readers directly. A custom string conversion,
a missing argument or a metadata index outside signed 32-bit integer
range goes through the original conversions. The readers keep their
permission checks and path validation. Each VM shares its own string
converter across registrations. Setup looks up the six direct handlers
in Rust and reserves space for the Lua dispatch table.

| Lua workload, ms | Baseline | Updated | Change |
| --- | ---: | ---: | ---: |
| `arithmetic` | 0.107 | 0.121 | +12.7% |
| `hash` | 2.154 | 2.394 | +11.1% |
| `convar` | 7.765 | 7.547 | -2.8% |
| `state` | 4.074 | 2.358 | -42.1% |
| `simulation` | 1.331 | 1.197 | -10.1% |
| `named` | 1.079 | 0.845 | -21.7% |
| `hashed` | 1.023 | 0.971 | -5.1% |
| `registry` | 48.372 | 44.545 | -7.9% |
| `kvp` | 4.488 | 4.425 | -1.4% |
| `kvpmutation` | 16.324 | 16.104 | -1.3% |
| `kvpscan` | 4.006 | 3.785 | -5.5% |
| `files` | 317.437 | 306.843 | -3.3% |
| `password` | 331.448 | 333.612 | +0.7% |

The [server benchmark](../tools/server_benchmark.py) ran with both
launch orders. Each Lua row pools 18 batches per executable.
The 13 checksums match across builds and launch orders, including
the pre-edit run before the concurrent main update. The timings
above use only the two builds based on `b213b83`. The state batch
performs 25,000 reads. The named and hashed batches each make
4,000 calls over 500 iterations.

The state batch fell by 42.1% and mixed named calls by 21.7%.
The mixed hash dispatch batch improved by 5.1% while the isolated
`GetHashKey` batch took 11.1% longer. The arithmetic control rose
by 0.014 ms. The mixed and isolated timings cover different calls.

A shorter diagnostic ran just the ten probes below in the same order
as the original suite, skipping the other three. Each server ran alone
in six alternating launch pairs. These medians pool 54 batches per
executable. All checksums agreed. A prototype with one generic string
wrapper had increased KVP read times by 10.1% in this test. Keeping
the existing one-argument path separate reduced that gap to 4.0%.
The named hash implementation is unchanged but the 7.7% regression
in this test remains unexplained. All six pairs showed slower
hash batches and faster state and registry batches.

| Repeated Lua workload, ms | Baseline | Updated | Change |
| --- | ---: | ---: | ---: |
| `arithmetic` | 0.135 | 0.131 | -2.9% |
| `hash` | 2.299 | 2.475 | +7.7% |
| `convar` | 8.322 | 7.959 | -4.4% |
| `state` | 4.139 | 2.372 | -42.7% |
| `simulation` | 1.320 | 1.225 | -7.2% |
| `named` | 1.001 | 0.855 | -14.6% |
| `hashed` | 1.031 | 0.981 | -4.8% |
| `registry` | 45.341 | 38.992 | -14.0% |
| `kvp` | 4.341 | 4.514 | +4.0% |
| `kvpscan` | 3.891 | 3.900 | +0.2% |

Four additional probes isolate the named calls from the mixed batches.
Both launch orders produced identical checksums for all four probes.
Each row covers 18 batches of 5,000 calls per build. The path workload
also extracts the last component using a Lua pattern.

| Individual workload, ms | Baseline | Updated | Change |
| --- | ---: | ---: | ---: |
| `text` | 3.363 | 2.382 | -29.2% |
| `count` | 3.209 | 1.878 | -41.5% |
| `metadata` | 4.550 | 2.829 | -37.8% |
| `path` | 17.392 | 16.511 | -5.1% |

## HTTP control

| Connection / workers | req/s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: |
| keep_alive/1 | 4731.0 to 5078.7 | 0.173 to 0.174 | 0.284 to 0.281 |
| keep_alive/8 | 6503.9 to 6548.8 | 1.038 to 1.059 | 2.424 to 2.358 |
| keep_alive/32 | 6066.6 to 6119.7 | 4.065 to 3.999 | 11.113 to 10.781 |
| new_tcp/1 | 335.7 to 311.2 | 0.445 to 0.453 | 15.967 to 15.814 |
| new_tcp/8 | 3774.5 to 3797.1 | 1.958 to 1.967 | 3.064 to 3.148 |
| new_tcp/32 | 3659.0 to 3688.0 | 7.948 to 7.850 | 13.286 to 13.438 |

Each row pools 14 trials per executable against `/dynamic.json`.
Trials use 192, 40 or 16 requests per worker at 1, 8 or 32 workers.
Latency columns show the medians of the within-trial percentiles.

Keep-alive throughput rose slightly at eight and 32 workers. Single
worker throughput with new TCP connections fell 7.3%. The changes
leave the HTTP server untouched. Loopback measurements include
the client and host scheduling effects.

## Startup and assets

The [startup benchmark](../tools/startup_stream_benchmark.py) verifies
discovery and running resources, script completion, advertised hashes
and SHA-1 of every response. Readiness includes launch through the
first successful `/info.json`. Download times sum the GET requests,
excluding client-side hashing. Both layouts contain 32 MiB. The first
table uses nine shuffled rounds per build after warm-up, with each
build run separately.

| Startup fixture, ms | Baseline | Updated | Change |
| --- | ---: | ---: | ---: |
| `empty` ready | 72.501 | 89.489 | +23.4% |
| `discover32` ready | 90.273 | 100.298 | +11.1% |
| `start32` ready | 231.917 | 224.914 | -3.0% |
| `server_only32` ready | 183.734 | 191.016 | +4.0% |
| `start1` ready | 83.258 | 82.829 | -0.5% |
| `one_script` ready | 84.584 | 83.539 | -1.2% |
| `many_scripts` ready | 107.258 | 108.017 | +0.7% |
| `one_stream` ready | 84.418 | 79.575 | -5.7% |
| `one_stream` download | 70.094 | 71.905 | +2.6% |
| `many_streams` ready | 84.500 | 90.315 | +6.9% |
| `many_streams` download | 153.673 | 145.107 | -5.6% |

A separate check reused the same fixture directory for both builds,
warmed each executable once per layout and alternated launch order for
12 pairs per layout. The following medians cover those paired runs.

| Alternating builds, ms | Baseline | Updated | Change |
| --- | ---: | ---: | ---: |
| `one_stream` ready | 90.045 | 87.237 | -3.1% |
| `one_stream` download | 85.587 | 77.244 | -9.7% |
| `many_streams` ready | 79.428 | 79.694 | +0.3% |
| `many_streams` download | 126.493 | 169.754 | +34.2% |
| `start32` ready | 219.425 | 219.760 | +0.2% |
| `server_only32` ready | 207.670 | 202.260 | -2.6% |
| `discover32` ready | 97.327 | 95.770 | -1.6% |
| `many_scripts` ready | 109.343 | 108.445 | -0.8% |

Paired startup changed by 0.34 ms with 32 started resources and fell
by 5.41 ms for 32 server-only resources. The updated build was faster
in six and eight of the twelve pairs respectively. The 128-file
download median rose by 34.2% with only four faster pairs. The
single-file median fell by 9.7% with seven faster pairs. Even the
earlier prototype without read-ahead saw a 17.7% decrease for the
128-file transfer. Both versions use the baseline download code.
These timings are sensitive to host conditions and do not establish
a general streaming improvement.

### Discarded read-ahead experiment

A prototype kept a single window of up to 1 MiB for adjacent reads of
64 to 512 KiB from one pack. In 12 alternating launch pairs, the
128-file median rose from 134.42 to 149.57 ms. A second check kept
both processes and connections warm. Sequential requests used 136.22
and 132.92 million server cycles per pass, down 2.4%. Fetching even
files first and odd files second used 140.09 and 143.80 million cycles,
up 2.6%. Wall times varied widely. The sequential medians were 99.56
and 97.66 ms and the reordered medians were 107.02 and 150.58 ms.
The small sequential saving did not justify the extra memory or the
reordered result. The final patch leaves packed delivery unchanged.

## Reproduction

Build `b213b83` and the updated revision with
`cargo build --release --locked` in the same Windows environment.
Save each `target/release/fxserver-rust.exe` separately as `base.exe`
and `new.exe`. Use the [commands and paired Python driver](runtime-performance.md#reproduction)
with these binaries. Extend the driver's last case list with
`start32`, `server_only32`, `discover32` and `many_scripts` for the extra
paired launch measurements. Use the same input directory within each
pair and keep other CPU and disk workloads stable.

For the four individual calls, substitute the following dictionary for
`b.PROBES` in the paired driver. Run each executable alone, in both
orders, and omit HTTP trials. The initial 25,000-iteration metadata
probes exceeded the baseline Lua instruction budget. Both builds used
5,000 iterations for the comparison with the same instruction limit.

```python
probes = {
    "text": b.LuaWorkload(f"#GetConvar('{b.VARIABLE}', '')", iterations=5000),
    "count": b.LuaWorkload("GetNumResourceMetadata(resource, 'description')", iterations=5000),
    "metadata": b.LuaWorkload("#GetResourceMetadata(resource, 'description', 0)", iterations=5000),
    "path": b.LuaWorkload("#GetResourcePath(resource):match('[^/\\\\]+$')", iterations=5000),
}
```

For the warm download check, start one process per build in separate
`many_streams` fixture directories. Open one persistent connection per
server and use the local session setup from `startup_stream_benchmark.download`.
Fetch all files in order, then repeat with `names[::2] + names[1::2]`.
For each layout discard one warm-up pass and alternate process order
for 12 pairs. Sample `tools.timer_benchmark.process_cycles` around
each pass and sum GET durations separately. Verify each SHA-1 outside
the timed GET. The discarded implementation is absent from both
binaries in the main comparison.
