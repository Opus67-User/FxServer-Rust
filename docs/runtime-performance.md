# Lua timers, numeric convars and stream downloads

December 12, 2026 on Windows, AMD Ryzen 5 5500, rustc 1.100.1 MSVC,
Python 3.12.14. Both executables came from `cargo build --release --locked`
on the same machine. The baseline was a clean clone of `22a4733`.
The candidate on `dev` applied this patch on top of `6029811`, which
differs from `22a4733` only in the working ledger. Both include the
Mumble integration. These are Rust-to-Rust comparisons using loopback,
with no stock server or game client. Medians include host scheduling noise.
The SHA-256 digests of the measured binaries were
`DA1814F4252AD5D8015A1C201DBE39D031CE56CF4C2633D87CB965928D228DF5`
and `7589681E4C0354B427FD1053DEFCB596A0C98E06810D1DACCBE3CF5D6BA44FC7`
respectively.

## Scheduler

Previously the scheduler searched all pending entries to cancel one ID,
find the next wake-up or gather due callbacks. The new deadline index
orders timers by wake time and then registration sequence. Each tick
sorts its due snapshot by registration sequence before dispatch.
Callbacks may cancel later due entries or schedule new work. Resumed
threads keep their original public IDs while receiving new sequence
numbers. A hash map holds tasks by their stable IDs. Awaited references
without a deadline stay out of the deadline index. Cancellation on shutdown sorts
the remaining tasks by sequence before notifying their callers.

[Timer benchmark](../tools/timer_benchmark.py) starts a separate process
for each sample, alternating build order. The cancellation case registers
10,000 two-minute timers and checks every cancellation in reverse order.
Lua reports elapsed milliseconds with `GetGameTimer`. For the remaining
cases the observer measures the server process with
`QueryProcessCycleTime` across 200 consecutive `Wait(0)` resumptions after
a 200 ms warm-up. The empty control still has the observer coroutine.
The active case adds 1,000 coroutines yielding every tick in two groups
of 500 started one tick apart. The fixture checks the total of 200,000 background
resumptions. Starting all 1,000 on one tick exhausted the baseline VM's
instruction budget when the hooks fired together. That run was excluded.
The instruction and memory limits remain unchanged. Process cycles
include all server threads. They do not measure frame latency, wall time
or system-wide CPU utilization.

| Timer workload | Baseline | Updated | Change |
| --- | ---: | ---: | ---: |
| Register 10,000 timers (7 trials), ms | 20.000 | 23.000 | +15.0% |
| Cancel 10,000 timers (7 trials), ms | 138.000 | 4.000 | -97.1% |
| 10,000 sleeping timers (5 trials), million cycles | 446.044 | 105.076 | -76.4% |
| No background timers (3 trials), million cycles | 102.397 | 102.803 | +0.4% |
| 1,000 active coroutines (3 trials), million cycles | 1748.142 | 1874.453 | +7.2% |

The index reduces the cost of finding sleeping timers and cancellation.
It adds work on insertion and on every yield. All three active samples
used more cycles on the updated build. The 7.2% increase for the dense
workload is a trade-off for the 76.4% reduction in the sleeper case.
The control with no background timers changed by 0.4%. These cases
cannot predict the net effect for a particular resource mix.

## Lua natives and HTTP

Moving only the scalar conversion into C left the mixed
named workload essentially flat. It was discarded. The retained change
calls the existing numeric convar reader directly when the name is a
string without a custom `__tostring` and the default is absent, nil,
boolean or a signed 32-bit integer. The original converters handle other
values and can yield. Both paths use the same permission checks, live
convar state and parsers. There is no cached convar value.

The [existing benchmark](../tools/server_benchmark.py) ran once on the
original baseline at `a8ee737` before changes, then again with the two
Mumble-enabled executables in both launch orders. The following tables use only the two paired runs. Lua times
are milliseconds per batch, pooled across 18 measured batches per build.
All 13 workload checksums agreed across both builds, both orders and
the initial run. The two mixed workloads use different resource names.
The `convar` batch performs 25,000 integer reads and the two mixed
batches each run 500 iterations. Timings use stdout markers. Small batches
are sensitive to reader scheduling.

| Lua workload, ms | Baseline | Updated | Change |
| --- | ---: | ---: | ---: |
| `arithmetic` | 0.104 | 0.096 | -7.1% |
| `hash` | 2.150 | 2.224 | +3.5% |
| `convar` | 11.436 | 6.514 | -43.0% |
| `state` | 4.186 | 3.919 | -6.4% |
| `simulation` | 1.194 | 1.446 | +21.1% |
| `named` | 1.245 | 1.037 | -16.7% |
| `hashed` | 0.937 | 0.983 | +4.9% |
| `registry` | 43.914 | 40.799 | -7.1% |
| `kvp` | 4.405 | 4.389 | -0.4% |
| `kvpmutation` | 13.139 | 13.069 | -0.5% |
| `kvpscan` | 3.508 | 3.585 | +2.2% |
| `files` | 250.600 | 253.224 | +1.0% |
| `password` | 303.689 | 304.692 | +0.3% |

The integer read and mixed named calls improved. The hash-dispatched
batch took 4.9% longer. The pure Lua simulation also took 21.1% longer
in this sample. Its loop does not call any of the changed functions.
No general speedup of Lua execution follows from the convar results.

Throughput is requests per second. Latencies are medians of the per-trial
p50 and p95 in milliseconds. There were 14 trials per cell, alternating
request order within each run. Each pair shows baseline followed by
candidate. The route was `/dynamic.json`. Its implementation did not
change. The largest relative throughput drop was 8.0% for one fresh TCP
connection at a time.

| Connection / workers | req/s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: |
| keep_alive/1 | 5508.4 to 5436.9 | 0.169 to 0.168 | 0.214 to 0.217 |
| keep_alive/8 | 7094.7 to 7029.9 | 0.955 to 0.946 | 2.105 to 2.169 |
| keep_alive/32 | 6744.0 to 6699.3 | 3.525 to 3.538 | 9.642 to 9.757 |
| new_tcp/1 | 439.5 to 404.4 | 0.408 to 0.408 | 15.488 to 15.518 |
| new_tcp/8 | 4124.0 to 4027.0 | 1.846 to 1.867 | 2.716 to 2.743 |
| new_tcp/32 | 3964.5 to 4008.1 | 7.359 to 7.390 | 12.165 to 12.146 |

## Asset delivery

The packed response now reads at most 1 MiB per blocking task, previously
256 KiB. A single 32 MiB transfer needs 32 reads instead of 128. This
trades up to 768 KiB extra buffer space per simultaneous large read for
fewer blocking-pool submissions and file-lock acquisitions. The server
still reads on demand and caps each chunk at the remaining entry length.
The [concurrent test](../src/server/client_resources/custom/packed.rs)
checks distinct adjacent entries with partial final chunks.

The [startup fixture](../tools/startup_stream_benchmark.py) uses a warm
filesystem and a warm pack, one warm-up and nine shuffled launches per
case per build. Readiness ends with the first complete status response.
Download time sums authenticated GETs over a single connection, excluding
configuration and checksum time. Both layouts total 32 MiB. All advertised
and downloaded SHA-1 hashes matched.

| Startup fixture, ms | Baseline | Updated | Change |
| --- | ---: | ---: | ---: |
| `empty` ready | 70.316 | 70.195 | -0.2% |
| `discover32` ready | 85.565 | 81.912 | -4.3% |
| `start32` ready | 178.865 | 174.411 | -2.5% |
| `server_only32` ready | 188.029 | 164.621 | -12.4% |
| `start1` ready | 79.522 | 71.038 | -10.7% |
| `one_script` ready | 82.536 | 71.057 | -13.9% |
| `many_scripts` ready | 102.815 | 92.128 | -10.4% |
| `one_stream` ready | 72.405 | 72.271 | -0.2% |
| `one_stream` download | 80.077 | 65.440 | -18.3% |
| `many_streams` ready | 86.244 | 72.982 | -15.4% |
| `many_streams` download | 57.582 | 63.407 | +10.1% |

A separate check reused the same fixture directory for both builds,
warmed each executable once per layout and alternated launch order for
12 pairs per layout. The following medians cover those paired runs.

| Alternating builds, ms | Baseline | Updated | Change |
| --- | ---: | ---: | ---: |
| `one_stream` ready | 72.707 | 73.019 | +0.4% |
| `one_stream` download | 81.311 | 56.059 | -31.1% |
| `many_streams` ready | 73.740 | 74.104 | +0.5% |
| `many_streams` download | 50.678 | 58.669 | +15.8% |

The single file downloaded faster in 11 of 12 pairs. The 128-file case
was faster in 8 pairs, yet its pooled median rose by 15.8%. Its download
times ranged from 39 to 111 ms on the baseline and 39 to 84 ms on the
candidate. Each small file already fitted one read before the patch.
Only the large-file case shows a clear improvement in the paired sample.
There is no measurement here of cold-disk loading, game mounting, WAN
throughput or peak memory under concurrent downloads.

## Further experiments

- Separate file open, path resolution and read timings for the 2,000
  file reads in the `files` batch. Keep path containment and visibility
  of edits made by scripts and external writers.
- Measure startup with a real many-file resource pack and concurrent
  downloaders. Compare request latency and peak memory while varying
  I/O size. The synthetic 128-file workload needs a larger paired sample.
- Profile per-resource scheduling across many idle VMs. The main loop
  still checks each VM for deadlines and resets instruction budgets.
  Verify lifecycle transitions, cross-resource wakes and profiler frames
  before changing which VMs participate.

## Reproduction

Save the baseline release as `base.exe` and the candidate as `new.exe`
outside the checkout. Run from the repository root with the same power
plan and background load.

```powershell
python -B tools/timer_benchmark.py D:\bench\base.exe D:\bench\new.exe D:\bench\timers.json
python -B tools/startup_stream_benchmark.py D:\bench\base.exe D:\bench\startup-base.json
python -B tools/startup_stream_benchmark.py D:\bench\new.exe D:\bench\startup-new.json
```

For the paired Lua and HTTP measurements run the following Python from
the repository root. The helper uses fresh fixture directories for every
launch. Both servers stay alive for each HTTP comparison.

```python
from contextlib import ExitStack
from pathlib import Path
from tempfile import TemporaryDirectory
from tools import server_benchmark as b
from tools import startup_stream_benchmark as streams

root = Path(r"D:\bench")
checksums = {}
for order in (["base", "new"], ["new", "base"]):
    with ExitStack() as stack:
        servers = {}
        for label in order:
            scratch = Path(stack.enter_context(TemporaryDirectory()))
            names = b.write_fixtures(scratch, b.PROBES)
            server, _ = b.launch(stack, root / (label + ".exe"), scratch, names, "<unused>", False)
            servers[label] = server
            for probe in b.PROBES:
                samples = server.lua_samples(probe)
                for _, checksum in samples:
                    assert checksums.setdefault(probe, checksum) == checksum
                print(label, probe, samples)
        print(b.run_http(servers, order))

with TemporaryDirectory() as tmp:
    for case in ("one_stream", "many_streams"):
        args = streams.fixture(Path(tmp) / case, case)
        for i in range(13):
            for name in (("base", "new") if i % 2 == 0 else ("new", "base")):
                row = streams.measure(root / (name + ".exe"), case, args)
                if i:
                    print(name, case, row)
```
