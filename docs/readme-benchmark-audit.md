# December 1, 2026 Windows benchmark audit

The [README performance section](../README.md#performance-benchmark) uses one
maintained runner with four modes. This audit compares an unmodified Windows
FXServer 38781 against Rust before and after the Windows resource-file
experiment. The Rust starting point was `c6e38d6534976a8db8bba1c4355258855d9eb763`,
which includes the then-current `dev` and `main`. Both release binaries
were built with the recorded toolchain.

## Inventory

All commands below use [tools/server_benchmark.py](../tools/server_benchmark.py).
The result table gives the measured baselines and measured changes for each
row. The target is a Rust median at or better than stock for the primary
metric, with improvement in the changed workload and no verified regression.

| README entry | Mode or source | Workloads | Metric | Baseline and target | Status |
| --- | --- | --- | --- | --- | --- |
| Default comparison and mixed Lua/transport results | No mode flag | Arithmetic, mixed simulation, named and hashed natives, convars, resource state and registry, KVP reads, mutation and scan, resource files, bcrypt, and six `/dynamic.json` cases | Lua batch time, HTTP requests/s, client latency and response closures | 13 Lua and 6 HTTP measurements below. Lower time and higher throughput are better. | Measured in both launch orders |
| Integer dispatch | `--dispatch-only` | Implicit and explicit integer result markers on a configured convar | Time per 2,000-call Lua batch | 2 measurements below, at or below stock time | Measured in both launch orders |
| KVP durability | `--kvp-flush` | Write/read/delete with a final flush and write/read with 2,000 retained keys and a final flush | Time per 2,000-operation Lua batch including flush | 2 measurements below, at or below stock time | Measured in both launch orders |
| Populated-store misses | `--kvp-misses` | Read 2,000 distinct absent keys after populating and flushing the store | Lua batch time | 1 measurement below, at or below stock time | Measured in both launch orders |
| Historical same-host comparison | [Recorded Windows comparison](benchmarks.md#repeat-benchmark-on-the-same-windows-host) | Keep-alive and fresh TCP, plus arithmetic, hash, convar and resource-state calls | Requests/s, client p50/p95 and Lua batch time | Historical revisions and measurements in the linked report. The current default runner covers the same workload families. | Current versions remeasured above |
| Supplemental historical diagnostics | [Mixed Lua and transport notes](benchmarks.md#mixed-numeric-lua-prototype-and-transport-measurements) | Rust-only VM pilots, bcrypt kernel probes, and connect phases | Batch or call time, thread cycles and connect phase timings | Historical diagnostics have their own settings. The stock-facing target uses the canonical runner. | Current paired TCP and filesystem diagnostics below. The historical pilots have no README runner mode. |
| Quick-start local session and native parity | [Local session](local-fivem-session.md) and [native-parity config](../tests/native-parity.toml) | Connect/spawn and native behavior | Functional outcomes | No performance baseline defined by the README | Functional verification, separate from the benchmark results |

No separate README benchmark was found for client simulation, live
multiplayer, entity traversal, external database queries, or asset streaming.

## Baseline and reproduction

| Setting | Value |
| --- | --- |
| Date and host | December 1, 2026. Windows 11 Pro build 26300, AMD Ryzen 5 5500, 6 cores / 12 logical processors, about 15.9 GiB visible RAM, NTFS and the Ultimate Performance power plan. |
| Toolchain | Python 3.12.14 and rustc 1.100.1, x86_64-pc-windows-msvc, LLVM 23.1.5. Both Rust builds used `cargo build --release --locked`. |
| Stock artifact | Windows FXServer 38781, source `8cbec36a01aedf659430869cddaee6ac1c949d08`. Measured launcher SHA-256 `6fef8c145dfc190dbd5e7ec1d6c87921d45763afec8830276b69f98ea2ab0172`. [Pinned distribution](https://runtime.fivem.net/artifacts/fivem/build_server_windows/master/38781-8cbec36a01aedf659430869cddaee6ac1c949d08/server.7z) |
| Rust before | `c6e38d6534976a8db8bba1c4355258855d9eb763`. Executable SHA-256 `cc274ce747e52d0dca24c95f80663be875f330856176f0e34b38c9ab012d244b`. |
| Rust after | `0b8e0647f9f6bdf11343e62b3253d6d2b6a2fe7a`. Executable SHA-256 `4fd11ee16f0c1fb65da14f1c10687d26a155570e2d8f47b234ed3f47488d9c24`. |
| Runner | Git blob `e587ab9cf8572076375941d37af24887426aa5d2` at both revisions. |
| Server setup | Native Windows processes on the same host. Loopback with isolated temporary roots, same Lua resources, hostname, observable game/map names and capacity. No external DB or network workload. Rust KVP uses bundled SQLite and its journal. Stock KVP uses RocksDB. |
| Sampling | One discarded Lua warmup plus nine batches per workload, build and launch order. One HTTP warmup per server and cell, then seven alternating trials with 1, 8 or 32 clients. Two launch orders per mode and phase. Each full two-order phase includes 57,344 measured HTTP requests. |

Build the two Rust revisions in separate worktrees and target directories.
Copy each release executable to a separate path. Set the stock registration
key in the parent environment. From the repository root, run the original
suite in PowerShell and write its results into the directory containing the
unpacked evidence scripts.

```powershell
$evidence = "C:\bench\measurements"
$binaries = [ordered]@{
    baseline = "C:\bench\rust-before.exe"
    isolated = "C:\bench\rust-after.exe"
}
foreach ($build in $binaries.Keys) {
    foreach ($suite in @("full", "dispatch", "flush", "misses")) {
        $flag = switch ($suite) {
            "dispatch" { "--dispatch-only" }
            "flush" { "--kvp-flush" }
            "misses" { "--kvp-misses" }
        }
        foreach ($order in @("forward", "reverse")) {
            $argsForRun = @("--stock", "C:\bench\stock\FXServer.exe", "--rust",
                $binaries[$build], "--output", (Join-Path $evidence "$build-$suite-$order.json"))
            if ($flag) { $argsForRun += $flag }
            if ($order -eq "reverse") { $argsForRun += "--reverse-order" }
            python -B tools/server_benchmark.py @argsForRun
            if ($LASTEXITCODE) { throw "Benchmark failed for $build/$suite/$order" }
        }
    }
}
```

In the measurement bundle, `baseline-*.json` contains the starting
measurements, `candidate-*.json` the first file-handle experiment, and
`isolated-*.json` the scoped Windows helper experiment.
Their adjacent `.log` files contain the runner output. `summary.csv`
contains statistics by launch order and pooled, including min/max,
sample standard deviation and nearest-rank p95. The bundle includes
the analysis scripts, diagnostic inputs and diagnostic outputs.

To summarize a new run, call the unpacked scripts with the phases produced
by the command above. Include `candidate` between `baseline` and `isolated`
only when the first experiment's eight JSON files are present.

```powershell
python -B C:\bench\measurements\summarize.py baseline isolated
python -B C:\bench\measurements\report-tables.py isolated
```

## Integrity follow-up after the main update

The benchmark branch merged `f47b4ff` into `6b32328`. Both parents'
tracked paths were retained. Git's object integrity check passed.

A separate Windows startup fixture compares named and hash-based reads,
binary and empty files, read-only files, aliases, a missing path, a directory,
the byte limit, junctions inside and outside the resource, and a reread after
an intentional write. All 15 observations matched. SHA-256 confirmed that
all nine protected fixture files stayed unchanged per build. Formatting,
Clippy and 72 Rust tests passed in debug and release on the merged branch.
The merged release also matched all 63 scenarios in the recorded stock
startup comparison.

The focused follow-up reused the original file workload and checksum after
the merge. The baseline restored only
`src/scripting/natives/resource_files.rs` from `f47b4ff`. Four alternating
launch pairs, with one warmup and nine timed batches per launch, gave
321.077 ms before and 265.832 ms with the optimization (17.2% lower).
The improvement was 17.5% and 17.2% in the two launch orders. The two
executable SHA-256 digests are
`6dca234d95e9ad17c0d360ac3da0c8feff046308a665bfeed83ac48891cf275`
and `1da1f6c780bc9bed3e830b20d9f1222463c0ad5f5e291fa9ace5feb3b52c2f3d`.
This follow-up measures Windows local resource reads and preserves the
original stock-facing run and its revision IDs.

The reproduction command now writes both phases under the names consumed
by the summary scripts. All 16 argument sets were checked, and the archived
measurements generated 504 summary rows with just those two phases.

## Profiling and decisions

Windows Performance Recorder reported `0xc5585011` for the CPU, File I/O
and Network profiles. The following user-mode diagnostics characterize
the observed phases. They cannot attribute kernel stacks, Lua allocation
and GC pauses, or Winsock and scheduler delays independently.

| Area | Measured evidence | Decision and expected impact | Risk and rollback |
| --- | --- | --- | --- |
| File reads | On the 2,000-read, cached 11-byte input, 10 alternating trials per variant. The original path took a median 347.5 ms. Median resolve, type check plus open, and read/close were 158.9, 136.6 and 52.0 ms. Checking type on the open handle took 297.3 ms total with 79.4 ms for type check plus open. | Test the handle check in `src/scripting/natives/resource_files.rs` with the full runner. The diagnostic suggests a ~14% file-batch reduction. | Preserve canonical containment, check regular-file type, retain the bounded read and open afresh per call. Revert the isolated patch if the canonical measurement or behavior checks fail. |
| Fresh TCP | A separate three-trial phase diagnostic used the original client request shape. At 1 worker, median connect share was 61.3% on stock and 78.1% on Rust. Median per-trial connect p95 was 0.432 and 10.559 ms. At 32 workers the shares were 49.7% and 50.5%, with connect p95 of 7.374 and 7.148 ms. | Server CPU per trial was lower in the diagnostic on Rust. Separate user-mode totals cannot assign the end-to-end delay to the server. Obtain an ETW capture before considering listener changes. | An accept or transport change needs connection, shutdown and real-client coverage and coordination with the multiplayer task. No listener experiment in this branch. |
| Bcrypt | The canonical password row times three complete cost-11 checks. The upstream serial key schedule and historical thread-cycle measurements are recorded in the [feasibility plan](performance-next-steps.md#bcrypt-verification). This host's canonical sample is the current comparison. | Keep the full-cost verifier. A different backend would need evidence across salts, binary operands and passwords plus a constant-time comparison review. | Avoid result or intermediate caches for passwords. Changes to work factor, digest comparison or accepted inputs would change the contract. |
| Lua and KVP | The current arithmetic, mixed loop and durable flush batches have matching checksums. Per-workload wall-clock data is in the results and CSV. | Keep the tested Lua limits and KVP commit/flush policy. Profile VM allocation and native boundaries before choosing another optimization. | KVP timing does not cover external DB load or crash durability by itself. Existing recovery tests remain required. |

To repeat the diagnostics, unpack the evidence and point `FX_BENCH_REPO` at
the benchmark checkout. Use the same binaries and stock key as above.

```powershell
$env:FX_BENCH_REPO = "C:\bench\FxServer-Rust"
New-Item -ItemType Directory -Force fixture | Out-Null
[IO.File]::WriteAllBytes((Join-Path (Get-Location) 'fixture/payload.bin'), [byte[]](98,101,110,99,104,0,98,121,116,101,115))
rustc --edition 2024 -O file-diagnostic.rs -o file-diagnostic.exe
.\file-diagnostic.exe fixture
python -B tcp-diagnostic.py C:\bench\stock\FXServer.exe C:\bench\rust-before.exe tcp-diagnostic.json
python -B registry-diagnostic.py C:\bench\rust-after.exe registry-diagnostic.json
python -B rust-paired.py C:\bench\rust-before.exe C:\bench\rust-after.exe rust-paired.json
python -B rust-paired.py C:\bench\rust-before.exe C:\bench\rust-after.exe rust-paired-hashed.json --hashed-only
python -B rust-paired.py C:\bench\rust-before.exe C:\bench\rust-after.exe rust-paired-fresh.json --fresh-only
```

## Before and after

Each full run validated the same values for hostname, game type, map,
current clients and capacity. The Rust status body was 126 bytes. The stock
body was 126 or 127 bytes.

The primary table reports pooled median / nearest-rank p95 / sample standard
deviation. With 18 Lua batches or 14 HTTP trials, the p95 of these small
distributions equals the maximum. The second table reports the medians of
per-trial request p50 and p95 in milliseconds. Whole-run pooled per-request
percentiles would require individual request timings from the harness.
Positive Rust change is an improvement. Stock was remeasured after the patch.

| Suite / workload | Unit | Stock before | Rust before | Stock after | Rust after | Rust change | After vs. stock |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `full/arithmetic` | ms | 0.490 / 0.598 / 0.090 | 0.103 / 0.354 / 0.067 | 0.436 / 0.595 / 0.086 | 0.091 / 0.141 / 0.020 | +11.3% | 4.78× |
| `full/hash` | ms | 4.960 / 11.684 / 1.782 | 2.288 / 2.938 / 0.218 | 4.772 / 6.213 / 0.490 | 2.345 / 2.638 / 0.166 | -2.5% | 2.03× |
| `full/convar` | ms | 17.511 / 25.434 / 3.956 | 13.247 / 21.280 / 2.808 | 15.856 / 17.297 / 0.931 | 12.842 / 15.300 / 1.020 | +3.1% | 1.23× |
| `full/state` | ms | 6.474 / 10.004 / 1.285 | 4.454 / 5.217 / 0.449 | 6.069 / 6.791 / 0.329 | 4.361 / 5.734 / 0.494 | +2.1% | 1.39× |
| `full/simulation` | ms | 2.732 / 3.655 / 0.515 | 1.352 / 1.793 / 0.160 | 2.614 / 3.024 / 0.282 | 1.324 / 2.483 / 0.315 | +2.0% | 1.97× |
| `full/named` | ms | 1.915 / 3.111 / 0.445 | 1.290 / 1.873 / 0.212 | 1.823 / 2.996 / 0.352 | 1.433 / 1.861 / 0.174 | -11.1% | 1.27× |
| `full/hashed` | ms | 1.344 / 2.370 / 0.408 | 0.925 / 1.602 / 0.206 | 1.185 / 2.150 / 0.245 | 0.986 / 1.502 / 0.170 | -6.6% | 1.20× |
| `full/registry` | ms | 39.607 / 52.151 / 6.973 | 35.114 / 47.442 / 4.163 | 34.609 / 45.480 / 3.202 | 35.640 / 39.536 / 2.420 | -1.5% | 0.97× |
| `full/kvp` | ms | 15.150 / 45.955 / 7.981 | 4.644 / 6.878 / 0.695 | 14.123 / 17.626 / 1.014 | 4.311 / 5.456 / 0.489 | +7.2% | 3.28× |
| `full/kvpmutation` | ms | 31.288 / 57.090 / 7.807 | 15.331 / 21.858 / 2.060 | 27.665 / 29.672 / 1.400 | 15.430 / 22.511 / 2.130 | -0.6% | 1.79× |
| `full/kvpscan` | ms | 5.121 / 8.155 / 1.372 | 3.736 / 5.244 / 0.541 | 4.587 / 5.106 / 0.220 | 3.821 / 6.609 / 0.744 | -2.3% | 1.20× |
| `full/files` | ms | 471.288 / 660.547 / 73.071 | 356.625 / 457.673 / 40.030 | 435.193 / 445.250 / 11.974 | 295.233 / 326.337 / 14.546 | +17.2% | 1.47× |
| `full/password` | ms | 424.844 / 487.925 / 59.231 | 304.218 / 314.657 / 3.873 | 415.801 / 457.109 / 61.429 | 303.480 / 320.642 / 4.733 | +0.2% | 1.37× |
| `full/keep_alive/1` | req/s | 3,024 / 3,745 / 1,055 | 5,971 / 6,574 / 1,025 | 3,625 / 3,778 / 459 | 6,399 / 6,665 / 118 | +7.2% | 1.77× |
| `full/keep_alive/8` | req/s | 6,626 / 6,952 / 292 | 7,820 / 8,165 / 635 | 6,817 / 6,942 / 82 | 8,093 / 8,270 / 129 | +3.5% | 1.19× |
| `full/keep_alive/32` | req/s | 6,237 / 6,678 / 340 | 7,243 / 7,774 / 316 | 6,537 / 6,780 / 252 | 7,650 / 7,810 / 166 | +5.6% | 1.17× |
| `full/new_tcp/1` | req/s | 1,399 / 1,969 / 475 | 1,467 / 2,503 / 517 | 1,659 / 2,005 / 238 | 2,238 / 2,519 / 436 | +52.6% | 1.35× |
| `full/new_tcp/8` | req/s | 4,439 / 4,663 / 503 | 4,455 / 4,849 / 564 | 4,572 / 4,713 / 97 | 4,751 / 4,893 / 339 | +6.7% | 1.04× |
| `full/new_tcp/32` | req/s | 4,334 / 4,536 / 242 | 4,406 / 4,666 / 344 | 4,513 / 4,599 / 127 | 4,671 / 4,738 / 204 | +6.0% | 1.04× |
| `dispatch/plain` | ms | 1.115 / 2.211 / 0.278 | 0.553 / 0.905 / 0.099 | 1.124 / 1.305 / 0.081 | 0.556 / 1.141 / 0.145 | -0.5% | 2.02× |
| `dispatch/typed` | ms | 1.110 / 1.758 / 0.205 | 0.584 / 0.789 / 0.059 | 1.144 / 1.671 / 0.130 | 0.572 / 0.678 / 0.040 | +2.1% | 2.00× |
| `flush/mutationflush` | ms | 34.451 / 47.785 / 5.589 | 17.899 / 36.081 / 8.223 | 30.247 / 32.549 / 1.210 | 16.039 / 29.376 / 5.259 | +10.4% | 1.89× |
| `flush/retainedflush` | ms | 18.283 / 22.716 / 2.618 | 9.361 / 21.820 / 3.201 | 15.260 / 16.303 / 0.550 | 8.660 / 9.988 / 0.556 | +7.5% | 1.76× |
| `misses/absent` | ms | 1.860 / 2.804 / 0.286 | 0.633 / 1.237 / 0.197 | 1.881 / 2.688 / 0.324 | 0.622 / 0.975 / 0.110 | +1.7% | 3.02× |

### HTTP request latency

| Connection mode / workers | Stock before | Rust before | Stock after | Rust after |
| --- | ---: | ---: | ---: | ---: |
| `keep_alive/1` | 0.232 / 0.612 | 0.153 / 0.207 | 0.225 / 0.521 | 0.148 / 0.187 |
| `keep_alive/8` | 1.054 / 2.165 | 0.928 / 1.675 | 1.038 / 2.113 | 0.893 / 1.568 |
| `keep_alive/32` | 4.292 / 9.492 | 3.790 / 7.829 | 4.086 / 9.157 | 3.617 / 7.214 |
| `new_tcp/1` | 0.520 / 0.757 | 0.417 / 0.575 | 0.485 / 0.603 | 0.393 / 0.481 |
| `new_tcp/8` | 1.731 / 2.389 | 1.677 / 2.334 | 1.676 / 2.307 | 1.621 / 2.263 |
| `new_tcp/32` | 6.864 / 10.662 | 6.746 / 10.514 | 6.685 / 10.017 | 6.452 / 9.740 |

**Retained change.** The Windows build checks regular-file type using the
open file handle inside a separate non-inlined helper. It still resolves
the requested path, checks canonical containment before opening the file,
reopens the file per read and enforces the same byte limit. The non-Windows
path keeps its pre-open regular-file check. Revert [the isolated change](https://github.com/Pandatean/FxServer-Rust/commit/0b8e0647f9f6bdf11343e62b3253d6d2b6a2fe7a)
to restore the previous file path.

The file workload fell from 356.625 to 295.233 ms in the stock-facing
campaigns, a 17.2% reduction. The improvement held in both launch orders
(353.647 to 296.418 ms and 377.886 to 294.557 ms). A direct two-order Rust
comparison measured 334.977 to 275.346 ms, a 17.8% reduction. With the helper
isolated, the 24 hash-only launch pairs had pooled medians of 0.902 and
0.896 ms. The full direct Rust comparison gave 1.018 and 0.891 ms for
the same mixed hash workload. The isolated comparisons did not reproduce
the earlier variant's mixed-hash slowdown.

**Stock comparison.** The retained release led on 23 of 24 pooled
primary medians and on all six median HTTP request p95 values. The registry
batch was about 3.0% slower than stock by median (35.640 vs. 34.609 ms).
The direct Rust comparison measured 31.381 vs. 30.431 ms for the registry
batch, so it did not reproduce a regression versus the original Rust build.
A separate diagnostic on the retained build measured 31.281 ms for 5,000
Lua pattern matches on a preloaded resource path, 3.005 ms for the path
getter alone, 7.808 ms for the metadata pair, and 1.220 ms for enumeration.
These isolated medians are approximate attribution. They use separate
resources with their own paths and timers.

**Fresh TCP variability.** The single-client throughput was higher against
stock in both launch orders for the retained build. A direct, fresh-TCP-only
Rust test gave 1,986 versus 1,817 req/s pooled, with per-pair changes between
−33.1% and +18.8%. An A/A control with identical binaries gave 2,323 versus
2,443 req/s, with changes between −7.4% and +50.8%. Both diagnostics used
six launch pairs and the same request and trial settings. The observed
spread leaves the size and cause of any transport change unresolved.

**Verification.** Formatting, Clippy, 67 Rust tests in debug and release,
five Python tests and the native inventory check passed. The measured
release matched all 63 startup native observations against the recorded
stock FXServer 38781 log. The file test covers the original binary cases,
directories, path escapes and the size bound.

## Rejected inline file-handle variant

The first variant checked regular-file type on the open Windows handle
inside `read_file`. The file workload improved from 356.625 to 320.150 ms
against the initial Rust build, with p95 decreasing from 457.673 to 334.699
ms. This variant beat stock on all 24 pooled medians. At 32 fresh TCP clients
it trailed stock by 0.04% in one launch order.

The cross-campaign HTTP throughput decline was concurrent with lower stock
throughput in all six HTTP cells. A direct Rust A/B run gave a 5.9% decline at
one keep-alive worker and 2.9% at 32 workers. A separate six-pair targeted
pass with the same HTTP client gave 6,510 versus 6,505 req/s at one worker
and 7,269 versus 7,303 req/s at 32. The candidate full run also contained
a 177.120 ms KVP mutation batch. The paired full run contained a 1,263.262
ms candidate batch. In the targeted pass the KVP medians were 14.286 and
14.338 ms, with a maximum of 19.166 ms after the patch.

The mixed hash batch took longer in the full campaign and in the targeted
passes. In 24 alternating, hash-only launch pairs it was slower in 22.
The median per-pair increase was 2.6%, and the pooled medians were 0.893
and 0.919 ms. These measurements establish a repeatable executable-level
difference. They do not identify a build or scheduling mechanism.
The inline variant was discarded. Its executable SHA-256 begins
`41f2580a47b6405c`, and the evidence bundle contains its patch, full runs and
direct comparisons.

## Remaining work

1. Capture paired CPU, File I/O, TCP/IP and scheduling traces on a permitted
   Windows host. Confirm where fresh TCP time sits before changing the accept
   path. Keep the existing request shape, timing boundaries and launch-order
   controls.
2. Profile the general Lua pattern matcher and its allocations before
   optimizing registry queries. The path getter is a small part of the
   diagnostic. File diagnostic timings cover the cached small payload from
   this suite. Repeat with representative file sizes before drawing
   conclusions about asset streaming.
3. Keep the full-cost bcrypt backend as the reference. If a candidate emerges
   from a profile, verify multiple hashes and salts plus failure behavior and
   constant-time comparison before running the full suite.

No separate optional runtime experiment was promoted for the listener, VM or
bcrypt. Their performance work needs the profiling evidence above.

## Benchmark integrity

The canonical harness, timed workloads, fixture generation, sample counts,
checksum checks, timeouts, bcrypt work factor, Lua resource limits and
server launch configuration were kept identical between phases. User-mode
diagnostic scripts ran separately. The client phases and filesystem
microbenchmark do not replace the results from the unchanged runner.
