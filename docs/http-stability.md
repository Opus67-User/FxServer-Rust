# HTTP and pack transfer measurements

The comparison uses Windows on an AMD Ryzen 5 5500. The original comparison was already running when Windows Asset Escrow and Preview 8 packaging landed on main. We updated the separate clone to `3a35ea7` and merged that revision into dev as `d1da1a3`. Its diff against the updated main contains only the HTTP changes, pack reader, metrics and measurement tool. The [earlier comparison and discarded experiments](http-before-preview8.md) cover the original baseline. The two comparisons use different binaries and their samples are kept separate. Both releases used `cargo build --release --locked` on this machine. See the [reproduction commands](#reproduction) and [raw trials](observations/2026-12-13/http/preview8/).

## What changed

- Each listener passes one shared endpoint to the router. Status and client handlers share their state instead of cloning strings, channel receivers and session handles for every request. Dynamic status still tracks live players and the status publisher still replaces snapshots. The original HTTP body framing and socket settings remain in use.
- The shared pack reader records the position after each complete read. It skips redundant seeks, seeks again when readers switch offsets and invalidates the position before any fallible operation. After a jump it skips retaining a buffer for the next chunk. A sequential download can reclaim the last 1 MiB allocation when no other owner holds the bytes. If the previous write still owns the bytes, the next chunk uses a separate allocation. The last chunk ends at the original asset boundary. Reads are still demand-driven. There is no cross-request cache of asset contents.

## Measurement method

The standard HTTP suite serves `/dynamic.json`. The two releases run on loopback. Within each trial series the order alternates, then the entire test is repeated with the opposite launch order. Tables show medians. MAD is the median absolute deviation from the median, in the same units. Smaller MAD indicates less spread. Throughput improves when higher. Time and CPU cycles improve when lower. The sign of a percentage is the change from main to dev. Files beginning with `shared-` or `recheck-` contain the final comparisons and identify dev as `shared`.

- The status timing probe separates client connection setup, request transmission, response headers and body. Connection time includes Python socket setup. Request time starts after connecting and ends after reading the response. The table gives the median of 16 per-trial percentiles after warmup. Keep-alive samples reuse the connection after the first request. Server cycles per request include background work.
- The standard suite has 14 measured trials per HTTP mode. The two fresh TCP controls at eight workers use 24 trials each with 40 or 200 requests per worker. Standard Lua probes have nine samples per launch and four launches per build across both suites. The checksums must match the initial measurements.
- The steady-state transfer suite checks one 32 MiB file and 128 files totaling 32 MiB. It times the HTTP reads and verifies the SHA-1 of each response separately. Server process cycles include the intervening checks. The two invocations each reverse process order internally for a total of 80 trials per build and fixture.
- The parallel probe opens four connections for distinct packed extents of 8 MiB plus zero to three bytes. It times all four requests through SHA-1 verification, with 40 trials per build. The shared-pack control measures fresh launches using the same on-disk files, with 16 alternating pairs per pack creator. The startup control uses the existing nine trials. The p95 of downloads is the nearest-rank percentile across trials.

## Findings on the integrated revision

- **Downloads.** Over 240 matched pairs, the 32 MiB median fell 19.3% and p95 fell 8.9%. With 128 smaller files the median fell 5.8% and p95 fell 11.4%. Server cycles fell 26.8% and 6.2% respectively. The middle of each distribution spread out more, with MAD up 6.9% and 5.2%. The four-file p95 initially rose 12.3% and fell 1.8% in the additional series. The combined 360-pair median changed by −0.5%, p95 by −1.7% and cycles by +0.5%. The median change within pairs was +0.3%. These results do not establish a repeatable parallel throughput gain.
- **HTTP.** At eight established connections, median throughput rose from 7,884 to 7,940 requests/s. Throughput MAD fell from 90.5 to 42.5 requests/s and the server used 6.0% fewer cycles per request. Per-trial p95 rose from 2.038 to 2.053 ms. In the shorter standard test with eight keep-alive workers, throughput fell 0.3% and MAD increased. Both fresh TCP controls had lower throughput MAD, but the 32-worker fresh TCP trial showed more spread. With one new connection per request the client spent about 15.6 ms at p95 opening a socket. The subsequent HTTP request took about 0.65 ms at p95. Client connection setup remains a source of end-to-end variation.
- **Lua and startup.** All 13 workload checksums matched. Named and hashed probes improved 4.4% and 0.6% in the standard suite. Some other controls slowed, including the file probe by 1.2% and KVP scan by 1.9%. For 32 started resources the final 48-pair control measured 112.16 vs 116.37 ms to the first response. The listener appeared slightly earlier on dev. For 32 server-only resources the listener appeared 3.4% later. The client connection phase varied widely. The results are specific to this machine and do not guarantee that all workloads are regression-free.

| Release | SHA-256 |
| --- | --- |
| `3a35ea7` | `2BC4BD20F25F3B5143510EFE7CFD8BBC08263BE656B696604F259F90C542C5A1` |
| `d1da1a3` | `B4CFC8784EDE43A3D8158F463EB06669BF60399C8364E4681F3A2D3383872824` |

## Downloads

| Fixture | Main ms | Dev ms | Change | Main p95 ms | Dev p95 ms | Change | Main MAD ms | Dev MAD ms | Change | Main M cycles | Dev M cycles | Change |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 × 32 MiB | 54.06 | 43.73 | -19.1% | 85.29 | 76.63 | -10.2% | 9.179 | 13.52 | +47.2% | 72.11 | 51.32 | -28.8% |
| 128 × 256 KiB | 40.37 | 40.88 | +1.3% | 71.91 | 73.19 | +1.8% | 9.335 | 10.64 | +14.0% | 94.19 | 93.13 | -1.1% |
| 4 concurrent | 34.12 | 33.35 | -2.2% | 44.05 | 44.79 | +1.7% | 1.820 | 1.002 | -45.0% | 119.68 | 119.15 | -0.4% |
| Shared pack, 1 file | 51.54 | 43.48 | -15.6% | 71.75 | 79.63 | +11.0% | 8.812 | 10.44 | +18.5% | — | — | — |
| Shared pack, 128 files | 46.10 | 42.31 | -8.2% | 92.75 | 85.41 | -7.9% | 10.71 | 11.90 | +11.1% | — | — | — |

## Repeated download checks

To test whether the initial results held, we repeated the live transfer suite. Four more repetitions used the same two releases without recompilation, in AB, BA, BA, AB order. The files are named `recheck-1-*` through `recheck-4-*`. The following table combines **all six runs**, including the initial two above. The paired column reports the median change within pairs. Each CPU value counts millions of cycles.

| Workload | Pairs | Main ms | Dev ms | Change | Main p95 ms | Dev p95 ms | Change | Main MAD ms | Dev MAD ms | Change | Main cycles | Dev cycles | Change | Paired time | Paired cycles |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 32 MiB | 240 | 62.95 | 50.78 | -19.3% | 113.27 | 103.20 | -8.9% | 14.12 | 15.10 | +6.9% | 72.24 | 52.85 | -26.8% | -21.3% | -27.0% |
| 128 files | 240 | 54.79 | 51.60 | -5.8% | 156.15 | 138.35 | -11.4% | 17.80 | 18.72 | +5.2% | 108.15 | 101.49 | -6.2% | -4.2% | -2.9% |
| 4 concurrent | 120 | 34.86 | 34.87 | +0.0% | 46.11 | 51.79 | +12.3% | 1.353 | 1.705 | +26.1% | 126.81 | 128.26 | +1.1% | +0.2% | +0.7% |

## Concurrent transfer follow-up

In the first 120 pairs only six samples per build were above p95. We collected 12 additional series of 20 pairs in alternating launch order with identical executables and fixtures. Each trial includes connection setup, all four reads and SHA-1 validation. Total CPU cost is in millions of server process cycles.

| Series | Pairs | Main ms | Dev ms | Change | Main p95 ms | Dev p95 ms | Change | Main MAD ms | Dev MAD ms | Change | Main cycles | Dev cycles | Change | Paired time |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Original | 120 | 34.86 | 34.87 | +0.0% | 46.11 | 51.79 | +12.3% | 1.353 | 1.705 | +26.1% | 126.81 | 128.26 | +1.1% | +0.2% |
| Additional | 240 | 43.91 | 43.79 | -0.3% | 60.26 | 59.15 | -1.8% | 3.147 | 3.256 | +3.5% | 131.32 | 131.18 | -0.1% | +0.3% |
| Combined | 360 | 41.88 | 41.68 | -0.5% | 59.42 | 58.43 | -1.7% | 5.215 | 5.238 | +0.4% | 129.73 | 130.33 | +0.5% | +0.3% |

## HTTP request phases

| Clients | Main cycles/req | Dev cycles/req | Change | Main connect p95 µs | Dev connect p95 µs | Main request p95 µs | Dev request p95 µs | Change | Main request p99 µs | Dev request p99 µs | Change |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1-close | 998,031 | 959,518 | -3.9% | 15,544 | 15,572 | 658.55 | 651.35 | -1.1% | 787.05 | 752.35 | -4.4% |
| 8-close | 529,928 | 515,186 | -2.8% | 1,398 | 1,432 | 1,391 | 1,368 | -1.7% | 1,699 | 1,680 | -1.1% |
| 1-keep | 164,295 | 156,357 | -4.8% | 0.300 | 0.300 | 180.50 | 177.05 | -1.9% | 228.10 | 215.10 | -5.7% |
| 8-keep | 176,055 | 166,897 | -5.2% | 0.300 | 0.300 | 1,975 | 2,016 | +2.1% | 2,718 | 2,628 | -3.3% |

## Standard HTTP trials

| Mode / workers | Main req/s | Dev req/s | Change | Main p95 ms | Dev p95 ms | Change | Main MAD req/s | Dev MAD req/s | Change |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| keep alive/1 | 4,132 | 4,184 | +1.2% | 0.180 | 0.175 | -2.5% | 55.58 | 108.49 | +95.2% |
| keep alive/8 | 8,784 | 8,755 | -0.3% | 1.801 | 1.817 | +0.9% | 43.05 | 63.48 | +47.4% |
| keep alive/32 | 8,244 | 8,287 | +0.5% | 8.304 | 8.195 | -1.3% | 40.41 | 58.34 | +44.4% |
| new tcp/1 | 114.49 | 117.05 | +2.2% | 16.08 | 16.04 | -0.2% | 11.03 | 6.386 | -42.1% |
| new tcp/8 | 4,975 | 4,978 | +0.1% | 2.243 | 2.264 | +0.9% | 83.75 | 95.20 | +13.7% |
| new tcp/32 | 4,932 | 4,904 | -0.6% | 9.907 | 9.795 | -1.1% | 50.58 | 108.16 | +113.9% |
| new tcp/8/40 | 4,807 | 4,961 | +3.2% | 2.257 | 2.260 | +0.1% | 262.35 | 156.49 | -40.3% |
| new tcp/8/200 | 4,591 | 4,822 | +5.0% | 2.264 | 2.273 | +0.4% | 363.01 | 216.27 | -40.4% |

## Reusing established connections

The additional control opens sockets before the warmup and reuses them until the last trial. Each trial makes 1,024 requests spread across the workers. Each build has 32 measured trials per worker count across the two launch orders. Time includes the Python worker pool and JSON validation. Compare only within this control.

| Workers | Main req/s | Dev req/s | Change | Main p95 ms | Dev p95 ms | Change | Main MAD req/s | Dev MAD req/s | Change | Main cycles/req | Dev cycles/req | Change |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 7,048 | 7,112 | +0.9% | 0.166 | 0.167 | +0.4% | 55.00 | 57.50 | +4.5% | 155,612 | 150,996 | -3.0% |
| 8 | 7,884 | 7,940 | +0.7% | 2.038 | 2.053 | +0.7% | 90.50 | 42.50 | -53.0% | 170,173 | 159,913 | -6.0% |
| 32 | 7,691 | 7,714 | +0.3% | 8.291 | 8.298 | +0.1% | 63.50 | 48.50 | -23.6% | 172,364 | 163,752 | -5.0% |

## Standard Lua controls

| Probe | Main ms | Dev ms | Change | Checksum |
| --- | ---: | ---: | ---: | ---: |
| arithmetic | 0.087 | 0.090 | +4.1% | 1097952912 |
| hash | 2.204 | 2.179 | -1.1% | 249328651 |
| convar | 6.934 | 6.976 | +0.6% | 600000 |
| state | 2.025 | 2.022 | -0.1% | 25000 |
| simulation | 1.267 | 1.262 | -0.4% | 1420646235 |
| named | 0.809 | 0.774 | -4.4% | 735157013 |
| hashed | 0.906 | 0.900 | -0.6% | 735157513 |
| registry | 20.76 | 20.08 | -3.3% | 155000 |
| kvp | 4.264 | 4.282 | +0.4% | 165000 |
| kvpmutation | 12.72 | 12.87 | +1.1% | 2001000 |
| kvpscan | 3.343 | 3.408 | +1.9% | 1493693568 |
| files | 287.66 | 291.25 | +1.2% | 22000 |
| password | 304.79 | 304.56 | -0.1% | 3 |

## Isolated Lua controls

Twelve launches per build in alternating order ran just these three workloads. The table shows the median of 108 samples per probe and build. Times include observation of process output from Python. They are sensitive to scheduling.

| Probe | Main ms | Dev ms | Change | Checksum |
| --- | ---: | ---: | ---: | ---: |
| simulation | 1.253 | 1.240 | -1.0% | 1420646235 |
| named | 0.773 | 0.773 | +0.0% | 735157013 |
| hashed | 0.888 | 0.889 | +0.1% | 735157513 |

## Startup checks

| Fixture | Main ms | Dev ms | Change |
| --- | ---: | ---: | ---: |
| empty ready | 87.57 | 76.27 | -12.9% |
| discover32 ready | 88.51 | 101.63 | +14.8% |
| start32 ready | 100.36 | 102.68 | +2.3% |
| server_only32 ready | 104.12 | 106.45 | +2.2% |
| start1 ready | 90.48 | 78.30 | -13.5% |
| one_script ready | 79.94 | 82.55 | +3.3% |
| many_scripts ready | 116.72 | 107.62 | -7.8% |
| one_stream ready | 77.07 | 79.97 | +3.8% |
| one_stream download | 51.50 | 41.17 | -20.0% |
| many_streams ready | 91.02 | 81.16 | -10.8% |
| many_streams download | 53.06 | 44.87 | -15.4% |

## Follow-up startup controls

Some readiness times rose in the initial nine startup trials. These five fixtures use the same prepared directory for both builds with 24 alternating pairs after warmup. Readiness includes the first client connection and the complete info response.

| Fixture | Main ms | Dev ms | Change | Main p95 ms | Dev p95 ms | Change | Median paired change |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| discover32 | 100.47 | 100.75 | +0.3% | 122.08 | 121.68 | -0.3% | +3.0% |
| start32 | 106.36 | 112.73 | +6.0% | 131.94 | 125.54 | -4.9% | +6.4% |
| server_only32 | 95.19 | 105.50 | +10.8% | 108.91 | 121.23 | +11.3% | +5.2% |
| one_script | 83.70 | 86.55 | +3.4% | 105.46 | 104.93 | -0.5% | +1.0% |
| one_stream | 79.15 | 84.01 | +6.1% | 100.34 | 101.81 | +1.5% | +3.6% |

## Startup timing by phase

A final control used 48 alternating pairs after warmup. The first interval runs from process launch until the script has observed the listener and created its HTTP client. The second measures the explicit TCP connection. The third measures the info request and body read. Each column has its own median, so they need not add up to median readiness.

| Fixture | Main listen ms | Dev listen ms | Change | Main connect ms | Dev connect ms | Change | Main request ms | Dev request ms | Change | Main ready ms | Dev ready ms | Change |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| discover32 | 91.97 | 93.77 | +2.0% | 10.24 | 0.416 | -95.9% | 0.538 | 0.507 | -5.8% | 100.47 | 98.93 | -1.5% |
| start32 | 104.46 | 103.79 | -0.6% | 0.484 | 11.71 | +2317.2% | 0.549 | 0.569 | +3.8% | 112.16 | 116.37 | +3.7% |
| server_only32 | 91.68 | 94.80 | +3.4% | 12.10 | 13.52 | +11.7% | 0.571 | 0.557 | -2.5% | 105.65 | 105.95 | +0.3% |
| one_script | 80.00 | 81.63 | +2.0% | 0.535 | 0.454 | -15.3% | 0.505 | 0.490 | -2.8% | 85.92 | 86.65 | +0.9% |
| one_stream | 77.73 | 80.40 | +3.4% | 10.40 | 0.447 | -95.7% | 0.554 | 0.492 | -11.2% | 90.24 | 83.41 | -7.6% |

## How much did trial order matter?

Each entry below is the median percentage change within matching pairs of trials. This gives both runs in a pair the same local reference. The pooled tables above instead compare the medians of both builds. A result that changes sign with order calls for caution. Negative time changes and positive throughput changes favor dev. Each sustained transfer series already tests both launch orders.

| Workload | Metric | Forward series | Reverse series | Pooled pairs | Pairs favoring dev |
| --- | ---: | ---: | ---: | ---: | ---: |
| 32 MiB | ms | -14.7% | -26.4% | -23.5% | 55/80 |
| 32 MiB | CPU cycles | -27.5% | -31.2% | -30.1% | 80/80 |
| 128 files | ms | +5.3% | -6.9% | -1.5% | 41/80 |
| 128 files | CPU cycles | -2.7% | -1.0% | -1.3% | 52/80 |
| 4 concurrent | ms | +1.0% | -4.4% | -0.5% | 23/40 |
| 4 concurrent | CPU cycles | -0.6% | +1.8% | -0.3% | 22/40 |
| keep alive/1 | req/s | -1.3% | +0.8% | +0.1% | 8/14 |
| keep alive/8 | req/s | +0.0% | -0.4% | -0.2% | 6/14 |
| keep alive/32 | req/s | +0.4% | +0.6% | +0.5% | 8/14 |
| new tcp/1 | req/s | +0.5% | -2.8% | -0.3% | 7/14 |
| new tcp/8 | req/s | -0.3% | -0.4% | -0.3% | 6/14 |
| new tcp/32 | req/s | -0.4% | +0.5% | -0.1% | 7/14 |
| new tcp/8/40 | req/s | +0.6% | +1.1% | +0.8% | 15/24 |
| new tcp/8/200 | req/s | -2.7% | +2.4% | +1.9% | 13/24 |
| warmed 1-keep | req/s | +0.8% | +0.9% | +0.9% | 24/32 |
| warmed 8-keep | req/s | +0.1% | +1.1% | +0.6% | 18/32 |
| warmed 32-keep | req/s | -0.0% | +0.5% | +0.2% | 19/32 |
## Verification

A startup test caught a race at `/perf`. A scrape after the first resource observation could include resource histograms before any main tick had completed. The server now retains the samples and publishes the family once the first main tick has been recorded. A unit test covers that intermediate state and the original startup test runs unchanged. Other checks exercise response framing, access controls, concurrent transfers at different offsets, truncation, zero length, exact chunk boundaries and reuse while the previous buffer is still held.


To reproduce the separate 24-pair startup control from the repository root, save the following as a Python file and run it with the directory containing both executables as its only argument.

```python
from pathlib import Path
import json, tempfile, sys
sys.path.insert(0, "tools/benchmarks")
from startup_stream_benchmark import fixture, measure

root = Path(sys.argv[1]).resolve()
binaries = [root / "baseline.exe", root / "shared.exe"]
runs = {}
with tempfile.TemporaryDirectory() as work:
    for case in ("discover32", "start32", "server_only32", "one_script", "one_stream"):
        prepared = fixture(Path(work) / case, case)
        samples = runs[case] = {p.stem: [] for p in binaries}
        for i in range(25):
            for p in binaries if i % 2 == 0 else binaries[::-1]:
                sample = measure(p, case, prepared)
                if i:
                    samples[p.stem].append(sample)
(root / "shared-startup-control.json").write_text(json.dumps(runs, indent=2), encoding="utf-8")
```

Formatting, Clippy with warnings denied, and the complete debug and release test suites passed on the final revision. Each profile ran 426 tests successfully and skipped 67 ignored tests. Six Python comparator tests passed. The native inventory verified 385 hashes, four aliases and 78 RPC entries. The local Lua smoke run produced 63 records. This is a Rust-to-Rust comparison on Windows loopback. It does not measure stock server parity, a physical network, TLS or a live game client.

Before the Preview 8 integration, an earlier debug run of the socket experiment timed out in the admitted state bag UDP replication test. It passed three isolated reruns, the complete rerun and both final suites with unchanged timeouts. The original metrics startup test also passed five consecutive reruns after the fix.

A shared Cargo output directory initially returned the same main binary for both revisions. The SHA-256 comparison caught this while collecting status data. We excluded that attempt, rebuilt dev from the merged checkout, verified that the two hashes now differed and reran the release suite. The hash of the rebuilt dev executable matched the one used for the repeated measurements. The reproduction instructions use separate target directories.

## Reproduction

Use a separate target directory for each checkout. Build each checkout with `cargo build --release --locked` and save `target/release/fxserver-rust.exe` as `baseline.exe` and `shared.exe` respectively. Run the following PowerShell commands from the repository root with the updated tools from this report. Use separate ports on loopback and let the scripts run sequentially after compilation finishes.

```powershell
if ((Get-FileHash baseline.exe).Hash -eq (Get-FileHash shared.exe).Hash) { throw 'Identical builds' }
python -B tools/benchmarks/http_stability.py shared-lua.json baseline.exe shared.exe --lua-control
python -B tools/benchmarks/startup_stream_benchmark.py baseline.exe base-startup.json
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
foreach ($i in 1..12) {
    $bins = @('baseline.exe','shared.exe')
    if ($i % 2 -eq 0) { $bins = @('shared.exe','baseline.exe') }
    python -B tools/benchmarks/http_stability.py "shared-tail-$i.json" @bins --downloads
}
python -B tools/benchmarks/http_stability.py shared-startup-split.json baseline.exe shared.exe --startup
```
