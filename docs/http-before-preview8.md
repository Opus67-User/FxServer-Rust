# HTTP and pack transfer measurements

The comparison uses Windows on an AMD Ryzen 5 5500. A fresh clone and the fast-forwarded `dev` checkout both resolved to `16cfe84` before editing. The code at that revision matches `b684f87`. The subsequent ledger update at `297fbe2` changed no code. Both releases used `cargo build --release --locked` on this machine. See the [reproduction commands](#reproduction) and [raw trials](observations/2026-12-13/http/).

## What changed

- Each listener passes one shared endpoint to the router. Status and client handlers share their state instead of cloning strings, channel receivers and session handles for every request. Dynamic status still tracks live players and the status publisher still replaces snapshots. The original HTTP body framing and socket settings remain in use.
- The shared pack reader records the position after each complete read. It skips redundant seeks, seeks again when readers switch offsets and invalidates the position before any fallible operation. After a jump it skips retaining a buffer for the next chunk. A sequential download can reclaim the last 1 MiB allocation when no other owner holds the bytes. If the previous write still owns the bytes, the next chunk uses a separate allocation. The last chunk ends at the original asset boundary. Reads are still demand-driven. There is no cross-request cache of asset contents.

## Measurement method

The standard HTTP suite serves `/dynamic.json`. The two releases run on loopback. Within each trial series the order alternates, then the entire test is repeated with the opposite launch order. Tables show medians. MAD is the median absolute deviation from the median, in the same units. Smaller MAD indicates less spread. Throughput improves when higher. Time and CPU cycles improve when lower. The sign of a percentage is the change from main to dev. Files beginning with `shared-` or `recheck-` contain the final comparisons and identify dev as `shared`.

- The status timing probe separates client connection setup, request transmission, response headers and body. Connection time includes Python socket setup. Request time starts after connecting and ends after reading the response. The table gives the median of 16 per-trial percentiles after warmup. Keep-alive samples reuse the connection after the first request. Server cycles per request include background work.
- The standard suite has 14 measured trials per HTTP mode. The two fresh TCP controls at eight workers use 24 trials each with 40 or 200 requests per worker. Standard Lua probes have nine samples per launch and four launches per build across both suites. The checksums must match the initial measurements.
- The steady-state transfer suite checks one 32 MiB file and 128 files totaling 32 MiB. It times the HTTP reads and verifies the SHA-1 of each response separately. Server process cycles include the intervening checks. The two invocations each reverse process order internally for a total of 80 trials per build and fixture.
- The parallel probe opens four connections for distinct packed extents of 8 MiB plus zero to three bytes. It times all four requests through SHA-1 verification, with 40 trials per build. The shared-pack control measures fresh launches using the same on-disk files, with 16 alternating pairs per pack creator. The startup control uses the existing nine trials. The p95 of downloads is the nearest-rank percentile across trials.

## Findings on dev at `06bf067`

This comparison predates the merge of Preview 8. See the [updated comparison](http-stability.md) for the integrated version. Both builds used plain HTTP over Windows loopback.

Across six series the 32 MiB transfer median fell from 62.01 to 49.74 ms and its CPU cost fell 25.8%. Its p95 was 11.2% lower, although its MAD rose 53.5%. The 128-file median fell 2.7% and p95 fell 5.4%. Four simultaneous transfers changed little at the median and p95 fell 3.6%. SHA-1 checks passed.

On established connections the server used 3.2–4.5% fewer cycles per request. With eight workers, throughput changed from 7,677 to 7,692 requests/s and p95 from 2.084 to 2.077 ms. Single-worker and 32-worker throughput became less variable, but eight-worker MAD rose. Eight-worker fresh TCP throughput gained 7.9% in the standard suite and lost 8.5% and 6.7% in the controls. The direction depended on the test. The status probe includes a separate connection time to help interpret that result.

All 13 Lua checksums matched. Standard named and hashed native timings rose from 0.759 to 0.783 ms and from 0.912 to 0.916 ms. In an additional three-executable control, two identical copies of main took 1.072 and 1.100 ms for simulation, 0.765 and 0.769 ms for named calls and 0.890 and 0.902 ms for hashed calls. Dev took 1.131, 0.761 and 0.915 ms. These trials do not establish an absence of regressions.

| Release | SHA-256 |
| --- | --- |
| `16cfe84` | `0D3399EF1AA3E8F3734D46340966C1D3E3C35E517D58B0AF978758B34AB7C086` |
| `06bf067` | `3CF2D27A2A98981095B4DA0A7C1D73D4056AED4D72DE0131CE0D9B5E2B46A134` |

## Downloads

| Fixture | Main ms | Dev ms | Change | Main p95 ms | Dev p95 ms | Change | Main MAD ms | Dev MAD ms | Change | Main M cycles | Dev M cycles | Change |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 × 32 MiB | 63.59 | 53.72 | -15.5% | 95.99 | 80.08 | -16.6% | 8.518 | 9.906 | +16.3% | 77.04 | 57.47 | -25.4% |
| 128 × 256 KiB | 56.06 | 55.58 | -0.9% | 93.93 | 80.66 | -14.1% | 11.35 | 10.95 | -3.6% | 109.62 | 101.79 | -7.1% |
| 4 concurrent | 36.34 | 35.86 | -1.3% | 46.60 | 40.42 | -13.3% | 1.646 | 1.115 | -32.2% | 131.83 | 132.24 | +0.3% |
| Shared pack, 1 file | 58.75 | 49.61 | -15.5% | 92.12 | 88.35 | -4.1% | 12.24 | 15.26 | +24.6% | — | — | — |
| Shared pack, 128 files | 53.98 | 49.93 | -7.5% | 83.34 | 81.25 | -2.5% | 15.36 | 11.66 | -24.0% | — | — | — |

## Repeated download checks

To test whether the initial results held, we repeated the live transfer suite. Four more repetitions used the same two releases without recompilation, in AB, BA, BA, AB order. The files are named `recheck-1-*` through `recheck-4-*`. The following table combines **all six runs**, including the initial two above. The paired column reports the median change within pairs. Each CPU value counts millions of cycles.

| Workload | Pairs | Main ms | Dev ms | Change | Main p95 ms | Dev p95 ms | Change | Main MAD ms | Dev MAD ms | Change | Main cycles | Dev cycles | Change | Paired time | Paired cycles |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 32 MiB | 240 | 62.01 | 49.74 | -19.8% | 94.46 | 83.93 | -11.2% | 9.161 | 14.07 | +53.5% | 76.11 | 56.46 | -25.8% | -20.8% | -26.4% |
| 128 files | 240 | 52.89 | 51.45 | -2.7% | 87.21 | 82.47 | -5.4% | 12.36 | 12.27 | -0.8% | 108.84 | 99.20 | -8.9% | -2.8% | -6.8% |
| 4 concurrent | 120 | 36.22 | 36.05 | -0.5% | 46.19 | 44.52 | -3.6% | 1.505 | 1.215 | -19.2% | 133.64 | 132.70 | -0.7% | -0.8% | -0.3% |

## HTTP request phases

| Clients | Main cycles/req | Dev cycles/req | Change | Main connect p95 µs | Dev connect p95 µs | Main request p95 µs | Dev request p95 µs | Change | Main request p99 µs | Dev request p99 µs | Change |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1-close | 1,043,786 | 1,037,300 | -0.6% | 15,511 | 15,511 | 688.40 | 713.30 | +3.6% | 822.90 | 831.30 | +1.0% |
| 8-close | 566,119 | 552,242 | -2.5% | 1,490 | 1,496 | 1,454 | 1,431 | -1.6% | 1,749 | 1,787 | +2.2% |
| 1-keep | 175,916 | 167,287 | -4.9% | 0.300 | 0.300 | 184.75 | 182.15 | -1.4% | 227.10 | 222.60 | -2.0% |
| 8-keep | 185,892 | 181,651 | -2.3% | 0.300 | 0.300 | 2,054 | 2,051 | -0.1% | 2,854 | 2,819 | -1.2% |

## Standard HTTP trials

| Mode / workers | Main req/s | Dev req/s | Change | Main p95 ms | Dev p95 ms | Change | Main MAD req/s | Dev MAD req/s | Change |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| keep alive/1 | 4,276 | 4,166 | -2.6% | 0.184 | 0.185 | +0.5% | 404.47 | 236.80 | -41.5% |
| keep alive/8 | 8,342 | 8,343 | +0.0% | 1.871 | 1.922 | +2.7% | 178.86 | 196.38 | +9.8% |
| keep alive/32 | 7,953 | 7,977 | +0.3% | 8.259 | 8.382 | +1.5% | 61.07 | 55.13 | -9.7% |
| new tcp/1 | 105.30 | 114.61 | +8.8% | 16.07 | 16.08 | +0.1% | 7.435 | 17.71 | +138.1% |
| new tcp/8 | 4,200 | 4,533 | +7.9% | 2.259 | 2.320 | +2.7% | 573.09 | 466.65 | -18.6% |
| new tcp/32 | 4,745 | 4,778 | +0.7% | 10.20 | 10.16 | -0.4% | 72.55 | 55.73 | -23.2% |
| new tcp/8/40 | 4,743 | 4,342 | -8.5% | 2.353 | 2.352 | -0.1% | 179.56 | 562.13 | +213.1% |
| new tcp/8/200 | 4,660 | 4,348 | -6.7% | 2.311 | 2.344 | +1.4% | 252.22 | 228.92 | -9.2% |

## Reusing established connections

The additional control opens sockets before the warmup and reuses them until the last trial. Each trial makes 1,024 requests spread across the workers. Each build has 32 measured trials per worker count across the two launch orders. Time includes the Python worker pool and JSON validation. Compare only within this control.

| Workers | Main req/s | Dev req/s | Change | Main p95 ms | Dev p95 ms | Change | Main MAD req/s | Dev MAD req/s | Change | Main cycles/req | Dev cycles/req | Change |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 6,682 | 6,782 | +1.5% | 0.178 | 0.175 | -1.5% | 53.50 | 34.50 | -35.5% | 167,402 | 160,864 | -3.9% |
| 8 | 7,677 | 7,692 | +0.2% | 2.084 | 2.077 | -0.3% | 34.50 | 49.50 | +43.5% | 178,702 | 170,598 | -4.5% |
| 32 | 7,408 | 7,428 | +0.3% | 8.447 | 8.522 | +0.9% | 64.50 | 38.50 | -40.3% | 182,740 | 176,876 | -3.2% |

## Standard Lua controls

| Probe | Main ms | Dev ms | Change | Checksum |
| --- | ---: | ---: | ---: | ---: |
| arithmetic | 0.093 | 0.093 | -0.3% | 1097952912 |
| hash | 2.248 | 2.226 | -1.0% | 249328651 |
| convar | 6.927 | 6.818 | -1.6% | 600000 |
| state | 2.148 | 2.108 | -1.9% | 25000 |
| simulation | 1.113 | 1.153 | +3.5% | 1420646235 |
| named | 0.759 | 0.783 | +3.1% | 735157013 |
| hashed | 0.912 | 0.916 | +0.4% | 735157513 |
| registry | 20.85 | 20.84 | -0.1% | 155000 |
| kvp | 4.213 | 4.361 | +3.5% | 165000 |
| kvpmutation | 12.83 | 12.92 | +0.6% | 2001000 |
| kvpscan | 3.423 | 3.494 | +2.1% | 1493693568 |
| files | 254.59 | 256.11 | +0.6% | 22000 |
| password | 305.03 | 305.48 | +0.1% | 3 |

## Isolated Lua controls

Twelve launches per build in alternating order ran just these three workloads. The table shows the median of 108 samples per probe and build. Times include observation of process output from Python. They are sensitive to scheduling.

| Probe | Main ms | Dev ms | Change | Checksum |
| --- | ---: | ---: | ---: | ---: |
| simulation | 1.063 | 1.123 | +5.6% | 1420646235 |
| named | 0.761 | 0.770 | +1.2% | 735157013 |
| hashed | 0.892 | 0.912 | +2.2% | 735157513 |

## Startup checks

| Fixture | Main ms | Dev ms | Change |
| --- | ---: | ---: | ---: |
| empty ready | 80.57 | 88.97 | +10.4% |
| discover32 ready | 95.59 | 105.29 | +10.1% |
| start32 ready | 110.75 | 119.70 | +8.1% |
| server_only32 ready | 95.86 | 91.68 | -4.4% |
| start1 ready | 79.96 | 79.13 | -1.0% |
| one_script ready | 86.37 | 96.33 | +11.5% |
| many_scripts ready | 110.37 | 120.37 | +9.1% |
| one_stream ready | 81.31 | 82.69 | +1.7% |
| one_stream download | 69.49 | 42.01 | -39.5% |
| many_streams ready | 84.02 | 89.53 | +6.6% |
| many_streams download | 69.17 | 61.17 | -11.6% |

## How much did trial order matter?

Each entry below is the median percentage change within matching pairs of trials. This gives both runs in a pair the same local reference. The pooled tables above instead compare the medians of both builds. A result that changes sign with order calls for caution. Negative time changes and positive throughput changes favor dev. Each sustained transfer series already tests both launch orders.

| Workload | Metric | Forward series | Reverse series | Pooled pairs | Pairs favoring dev |
| --- | ---: | ---: | ---: | ---: | ---: |
| 32 MiB | ms | -21.0% | -14.0% | -18.2% | 55/80 |
| 32 MiB | CPU cycles | -26.7% | -25.8% | -26.2% | 79/80 |
| 128 files | ms | +4.3% | -7.1% | -5.4% | 45/80 |
| 128 files | CPU cycles | -7.8% | -6.6% | -6.9% | 58/80 |
| 4 concurrent | ms | -4.7% | +0.9% | -0.3% | 20/40 |
| 4 concurrent | CPU cycles | -1.7% | +0.7% | +0.3% | 19/40 |
| keep alive/1 | req/s | +1.5% | -0.4% | -0.2% | 6/14 |
| keep alive/8 | req/s | +0.9% | +0.5% | +0.7% | 9/14 |
| keep alive/32 | req/s | -1.5% | +0.7% | +0.3% | 9/14 |
| new tcp/1 | req/s | +2.3% | +18.8% | +5.8% | 8/14 |
| new tcp/8 | req/s | -0.1% | -1.7% | -0.9% | 6/14 |
| new tcp/32 | req/s | +1.0% | +0.1% | +0.2% | 11/14 |
| new tcp/8/40 | req/s | -0.8% | +1.4% | +0.4% | 13/24 |
| new tcp/8/200 | req/s | -2.3% | -3.3% | -2.3% | 6/24 |
| warmed 1-keep | req/s | +1.1% | +1.8% | +1.4% | 27/32 |
| warmed 8-keep | req/s | +0.1% | +0.6% | +0.4% | 22/32 |
| warmed 32-keep | req/s | +0.5% | +0.1% | +0.3% | 23/32 |
## Initial control and rejected changes

The initial control ran two byte-identical copies of the baseline. Their 32 MiB download medians were 60.53 and 67.94 ms. For 128 smaller files the medians were 94.86 and 84.32 ms. Median deviation from the median was 11–12 ms for a single file and 20–21 ms for 128 files. These measurements show how process placement and background load can affect individual comparisons.

A timing probe on the baseline found a median p95 of 14.73 ms for client connection setup and 0.60 ms for the subsequent HTTP operation with one fresh connection per request. A server handler cannot remove the time the client spends opening a socket. The measurements retain connection time in end-to-end throughput. Client connection reuse remains important.

Files named `first-*`, `second-*`, `third-*` and `fourth-*` are exploratory trials. The early split probe used the lower sample index for percentiles. The final probe uses nearest rank.

- The first version shared the router state and changed socket buffering. One-file median time improved but the slowest requests varied.
- Reading two 512 KiB chunks ahead with positioned file reads raised the four-download median CPU cost from 168 to 238 million cycles. The next version read small entries completely before returning their bodies. Time for 128 files rose from 65.76 to 80.58 ms. Both approaches were discarded.
- The fourth version reused released buffers and restored the original shared pack reader. Its benchmark overlapped a release test compilation, so it remains separate. The next complete comparison ran after all builds and tests finished.
- The files `forward-*`, `reverse-*`, `after-startup.json` and `warm-downloads.json` used the same buffer reuse as the final build and additionally requested TCP_NODELAY and a 512 KiB Windows send buffer on large writes. The four concurrent downloads took 47.28 vs 53.44 ms with main launched first and 36.62 vs 38.19 ms in reverse order. Pooled p95 rose from 56.22 to 62.13 ms. This combination was rejected. The final build keeps the original socket behavior. All tables above exclude these experiments.

- The `minimal-*` and `confirm-*` trials used the original socket settings and kept a buffer across interleaved reads. Across 120 pairs of four concurrent downloads the median rose from 36.58 to 38.92 ms and p95 from 45.41 to 53.40 ms. A separate 12-launch Lua simulation control also slowed from 1.076 to 1.240 ms.
- The `cursor-*` version tracked the next offset and reused released storage on sequential reads. It retained the experimental dynamic response and framing changes. The single-file p95 rose 16.6%. The `lean-*` variant also removed the shared endpoint and increased the small-file median 15.4%. The final revision keeps the shared endpoint and restores the original response construction and the lifetime of the status snapshot lock.

## Verification

A startup test caught a race at `/perf`. A scrape after the first resource observation could include resource histograms before any main tick had completed. The server now retains the samples and publishes the family once the first main tick has been recorded. A unit test covers that intermediate state and the original startup test runs unchanged. Other checks exercise response framing, access controls, concurrent transfers at different offsets, truncation, zero length, exact chunk boundaries and reuse while the previous buffer is still held.


Formatting, Clippy with warnings denied, and the complete debug and release test suites passed on the final revision. Each profile ran 413 tests successfully and skipped 65 ignored tests. Six Python comparator tests passed. The native inventory verified 385 hashes, four aliases and 78 RPC entries. The local Lua smoke run produced 63 records. This is a Rust-to-Rust comparison on Windows loopback. It does not measure stock server parity, a physical network, TLS or a live game client.

An earlier debug run of the socket experiment timed out in the admitted state bag UDP replication test. It passed three isolated reruns, the complete rerun and both final suites with unchanged timeouts. The original metrics startup test also passed five consecutive reruns after the fix.

## Reproduction

Build each checkout with `cargo build --release --locked` and save `target/release/fxserver-rust.exe` as `baseline.exe` and `shared.exe` respectively. Use the updated tools in PowerShell. Use separate ports on loopback and let the scripts run sequentially after compilation finishes.

```powershell
Copy-Item baseline.exe control.exe
python -B tools/benchmarks/rust_pair_benchmark.py base-runtime.json baseline.exe control.exe
python -B tools/benchmarks/resource_performance.py base-downloads.json baseline.exe control.exe --sustained
python -B tools/benchmarks/startup_stream_benchmark.py baseline.exe base-startup.json
python -B tools/benchmarks/http_stability.py base-split.json baseline.exe
python -B tools/benchmarks/http_stability.py shared-lua.json baseline.exe shared.exe --lua-control
foreach ($order in 'forward','reverse') {
    $bins = @('baseline.exe','shared.exe')
    if ($order -eq 'reverse') { $bins = @('shared.exe','baseline.exe') }
    python -B tools/benchmarks/http_stability.py "shared-$order-split.json" @bins
    python -B tools/benchmarks/resource_performance.py "shared-$order-downloads.json" @bins --sustained
    python -B tools/benchmarks/http_stability.py "shared-$order-parallel.json" @bins --downloads
    python -B tools/benchmarks/rust_pair_benchmark.py "shared-$order-runtime.json" @bins
    python -B tools/benchmarks/rust_pair_benchmark.py "shared-$order-tcp.json" @bins --tcp-control
}
python -B tools/benchmarks/startup_stream_benchmark.py shared.exe shared-after-startup.json
python -B tools/benchmarks/resource_performance.py shared-warm-downloads.json baseline.exe shared.exe --downloads
foreach ($order in 'forward','reverse') {
    $bins = @('baseline.exe','shared.exe')
    if ($order -eq 'reverse') { $bins = @('shared.exe','baseline.exe') }
    python -B tools/benchmarks/http_stability.py "shared-$order-established.json" @bins --established
}
foreach ($i in 1..4) {
    $bins = @('baseline.exe','shared.exe')
    if ($i -in (2,3)) { $bins = @('shared.exe','baseline.exe') }
    python -B tools/benchmarks/resource_performance.py "recheck-$i-downloads.json" @bins --sustained
    python -B tools/benchmarks/http_stability.py "recheck-$i-parallel.json" @bins --downloads
}
python -B tools/benchmarks/http_stability.py shared-lua-control.json control.exe shared.exe baseline.exe --lua-control
```
