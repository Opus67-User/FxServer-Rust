# Benchmarks

## FXServer 38781 vs FxServer-Rust

On December 12, 2026, Rust took less time on **16 of 18 Lua workloads in both launch orders** on one Windows machine. The clearest practical gains included reading stored values, reading configuration and loading small resource files. The registry workload was slower on Rust. Password verification changed direction with launch order.

These tests measure local script batches and HTTP status requests. They do not measure in-game FPS, player capacity, voice quality or OneSync latency. Both builds ran on the same Intel Core i7-13700H. An existing local server stayed running. Results include background activity, log delivery, OS scheduling and cache effects.

### Lua

Each row shows the median time per batch in milliseconds across 18 samples per server. The first batch in each run was discarded. The runner times the interval between console markers, so very short batches are especially sensitive to logging. The last two ratios divide stock time by Rust time using the nine-sample medians for each launch order. Above 1 means Rust was faster. All 18 workload checksums matched across both servers and orders.

| Workload | Iterations | Stock ms | Rust ms | Time change | Stock first | Rust first |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `arithmetic` | 25,000 | 0.220 | 0.034 | -84.8% | 8.57× | 5.13× |
| `hash` | 25,000 | 3.006 | 1.517 | -49.5% | 2.10× | 1.93× |
| `convar` | 25,000 | 11.059 | 5.285 | -52.2% | 2.34× | 2.05× |
| `state` | 25,000 | 4.386 | 2.878 | -34.4% | 1.78× | 1.42× |
| `simulation` | 25,000 | 1.382 | 0.867 | -37.2% | 1.60× | 1.59× |
| `named` | 500 | 1.210 | 0.696 | -42.5% | 1.75× | 1.72× |
| `hashed` | 500 | 0.789 | 0.704 | -10.8% | 1.20× | 1.11× |
| `registry` | 5,000 | 33.727 | 41.991 | +24.5% | 0.84× | 0.71× |
| `kvp` | 5,000 | 10.047 | 3.175 | -68.4% | 5.08× | 3.10× |
| `kvpmutation` | 2,000 | 17.183 | 8.915 | -48.1% | 2.01× | 1.52× |
| `kvpscan` | 300 | 3.163 | 2.553 | -19.3% | 1.30× | 1.27× |
| `files` | 1,000 | 187.205 | 123.857 | -33.8% | 1.55× | 1.49× |
| `password` | 3 | 287.048 | 285.360 | -0.6% | 1.07× | 0.91× |
| `plain` | 2,000 | 0.700 | 0.448 | -36.0% | 1.47× | 1.57× |
| `typed` | 2,000 | 0.701 | 0.449 | -36.0% | 1.52× | 1.58× |
| `mutationflush` | 2,000 | 18.317 | 10.311 | -43.7% | 1.73× | 1.81× |
| `retainedflush` | 2,000 | 9.732 | 6.343 | -34.8% | 1.54× | 1.53× |
| `absent` | 2,000 | 1.257 | 0.366 | -70.9% | 3.28× | 4.01× |

The [runner](../tools/server_benchmark.py) defines each operation. In particular, `kvp` reads an integer, float and string per iteration. Rust uses SQLite and stock uses RocksDB. The flush modes include the final flush. The file batch reads the same 11-byte resource twice per iteration, once by name and once by hash. Registry combines metadata, path, game name and resource enumeration. The password batch uses three cost-11 bcrypt checks.

### HTTP status

The client requested `/dynamic.json` over loopback. After warmup, each configuration ran seven alternating trials per launch order. The 57,344 measured requests exclude warmups. Throughput and p95 are medians of 14 trial values per server, not a single percentile across all requests. The two ratios divide Rust throughput by stock throughput separately for each launch order.

| Mode / workers | Stock req/s | Rust req/s | Stock p95 ms | Rust p95 ms | Stock first | Rust first | Close responses, stock / Rust |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| keep alive/1 | 558 | 6,356 | 14.124 | 0.191 | 11.08× | 9.76× | 438 / 0 |
| keep alive/8 | 6,483 | 11,963 | 2.023 | 1.373 | 1.48× | 1.17× | 672 / 0 |
| keep alive/32 | 8,015 | 9,844 | 8.391 | 6.901 | 1.19× | 1.11× | 896 / 0 |
| new tcp/1 | 106 | 102 | 15.995 | 16.092 | 1.02× | 0.88× | 2,688 / 2,688 |
| new tcp/8 | 3,479 | 4,162 | 2.254 | 2.127 | 1.16× | 1.06× | 4,480 / 4,480 |
| new tcp/32 | 5,264 | 4,532 | 9.489 | 9.492 | 0.83× | 1.02× | 7,168 / 7,168 |

With eight workers, Rust handled more requests per second in both orders, even with fresh connections. With 32 workers and fresh TCP, Rust's pooled throughput was lower and the order-specific results disagreed. Keep-alive allowed connection reuse, but stock closed some connections while Rust kept them open. The large single-worker gap includes reconnection costs. The initial response sizes were 126 bytes on both servers in the stock-first run and 127 versus 126 bytes in the Rust-first run.

### Reproduce

Use the [pinned Windows artifact](native-compatibility.md), Rust revision `dad84fb3b`, rustc 1.100.1 and Python 3.12.10. Supply the stock registration key through `CFX_BENCH_LICENSE_KEY` in the parent environment. Set `$stock` to the path of FXServer.exe. Run from the repository root with the default Cargo target directory.

```powershell
cargo build --release --locked
foreach ($mode in 'full','dispatch-only','kvp-flush','kvp-misses') {
    foreach ($first in 'stock','rust') {
        $flags = @()
        if ($mode -ne 'full') { $flags += "--$mode" }
        if ($first -eq 'rust') { $flags += '--reverse-order' }
        python -B tools/server_benchmark.py --stock $stock --rust target/release/fxserver-rust.exe --output "$mode-$first.json" @flags
        if ($LASTEXITCODE) { throw 'Benchmark failed' }
    }
}
```

[Raw measurements](observations/2026-12-12/stock-vs-rust.json) contain all eight outputs keyed by filename stem, including checksums and trial counts.

| Executable | SHA-256 |
| --- | --- |
| Stock | `6FEF8C145DFC190DBD5E7EC1D6C87921D45763AFEC8830276B69F98EA2AB0172` |
| Rust | `99265EF3EDE7C8E5BE6CC35CDC8923A9347413A42295BADC0170AF167962B935` |

## Resource performance on Windows, 13 December 2026

This comparison uses the Rust releases before and after the ten changes in `dcbf5b6` on `dev`. The reference checkout is `cc8a427`. Its source matches `9762932`, which only updates the work ledger. Both builds used `cargo build --release --locked` on the same Windows host with an AMD Ryzen 5 5500. The server and HTTP client ran locally. No signed game clients or public services took part.

| Executable | SHA-256 |
| --- | --- |
| baseline.exe | `04693C7F9A7788458825173A7061C6A55B2AC9F58D9DF7A989C81DD36D345AA3` |
| candidate.exe | `0D3399EF1AA3E8F3734D46340966C1D3E3C35E517D58B0AF978758B34AB7C086` |

### How to read the results

The [raw results](observations/2026-12-13/resources/) include every retained trial. The tables compare medians. Negative changes indicate lower time, cycles or memory. For requests per second, higher is better. These comparisons measure the combined release. They cannot isolate the effect of one code change from all the others.

- The targeted runner discards one warmup per executable, then alternates order over seven pairs per fixture. Each launch gets a fresh server directory and a shared fixture tree. The OS file cache remains enabled. Startup covers process creation through the first successful loopback `/info.json` response. Peak working set is sampled at that point. The CPU counters cover the whole server process.
- The idle fixture starts 128 real Lua VMs and samples 1.5 seconds after 200 ms of settling. Lua batches use the median of seven measured repetitions per process after a warmup. The millisecond game timer cannot resolve very short durations. The registry check requires the sum 1,024,000. The event check counts 1,000 calls in the emitting resource with 15 other subscribers. Canceled callbacks must stay silent on the following tick.
- The recursive and flat patterns each execute 128 files and assert the resulting counter. The flat case avoids recursive traversal. Each configuration trial uses 12 timed responses after three warmups. The runner verifies the resource document digest across launches, stream hashes against generated inputs, the archive download against its advertised SHA-1 and every packed download against the source bytes.
- The standard Lua and HTTP suites run three times in each launch order. Each probe has nine measured samples per launch. Every Lua checksum must agree. HTTP figures are medians of 42 trials per mode and concurrency, including the median of the per-trial p95 latencies. The separate standard startup suite uses nine trials per case. The timer suite checks 200 ticks with sleeping, empty and active queues.
- Two additional controls use the same fixture functions. The first repeats the long timer setup and cancellation 32 times per build. The second runs ten alternating pairs for each startup fixture with a separately prepared directory per build and a fixed shuffle seed. The first launch for each fixture is included in these controls.

### Interpretation and limits

All ten target medians fell. Starting script-free resources, enumeration, recursive traversal, archive preparation and configuration responses have the clearest results. The 1 ms event difference favors the candidate in only four of seven pairs. Treat it as inconclusive. The cancellation improvement is one game timer step. The slower 10,000-timer setup result reversed in the 32-pair control. The mixed registry workload improved in all six launches. Four other Lua probes took 0.9–1.4% longer in the pooled samples.

Background load changed during the session. For example, the exploratory pack baseline took about 396 ms compared with 2,030 ms in the paired trials. Both releases used the same fixture in each pair and the candidate took less time on all seven paired pack launches. The configuration fixture took 0.46 ms longer to start despite lower CPU cycles, memory and response time.

Eight fresh TCP workers lost 8.3% throughput in the main suite. Repeating the original length gave a 4.1% increase and longer trials gave a 1.5% decrease. The median p95 increased in both follow-ups. This remains a performance risk. The HTTP control exercises `/dynamic.json`. It does not measure the optimized resource configuration route.

The single-file transfer took 24.5% longer in the separate startup suite and 24.3% longer in ten paired launches. Each release won five pairs. The shared-pack check reversed the direction. For the live check, both processes stayed up for 20 measured downloads after one warmup, then the launch order was reversed with fresh processes. With one file, the candidate was faster in 19 of 40 pairs. Its median time went from 65.17 to 73.58 ms (+12.9%) and process cycles rose 0.9%. With 128 files the median went from 91.47 to 90.56 ms (−1.0%) and cycles rose 0.1%. The download loop and chunk size are unchanged. The data cannot rule out a transfer slowdown.

These are local results with a variable workload on the host. A dedicated machine would allow tighter bounds on the smaller timing differences. No benchmark here establishes zero regressions across all inputs.

### Target workloads

| Workload | Unit | Main | Dev | Change |
| --- | ---: | ---: | ---: | ---: |
| Start 128 resources without scripts | ms | 820.94 | 244.67 | -70.2% |
| Idle with 128 scripted VMs | M cycles/s | 32.45 | 29.70 | -8.5% |
| 2,000 counts across 512 registered resources | ms | 29.00 | <1 | below timer resolution |
| 1,000 local events across 16 VMs | ms | 146.00 | 145.00 | -0.7% |
| Cancel 4,096 yielded threads out of order | ms | 3.000 | 2.000 | -33.3% |
| Recursive glob with 128 Lua scripts | ms | 205.06 | 167.00 | -18.6% |
| 128 Lua files of about 64 KiB | ms | 170.38 | 160.93 | -5.5% |
| Configuration of 1,024 stream files | ms | 4.061 | 0.325 | -92.0% |
| Build a 48 MiB RPF and start | ms | 197.23 | 170.55 | -13.5% |
| Pack four 16 MiB and 60 small streams and start | ms | 2,029.69 | 1,503.35 | -25.9% |

### Resources at the first successful status request

| Fixture | Main M cycles | Dev M cycles | Main peak MiB | Dev peak MiB | Main ms | Dev ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| empty | 2,530.49 | 541.12 | 84.09 | 11.91 | 820.94 | 244.67 |
| idle | 2,521.79 | 2,452.71 | 83.20 | 83.11 | 812.27 | 792.36 |
| registry | 1,187.96 | 1,159.19 | 13.32 | 13.39 | 426.91 | 423.55 |
| events | 379.77 | 347.23 | 21.32 | 21.33 | 199.31 | 194.86 |
| cancel | 88.92 | 84.61 | 12.33 | 12.36 | 115.02 | 104.94 |
| glob | 417.40 | 267.87 | 12.38 | 12.45 | 205.06 | 167.00 |
| source | 300.90 | 273.51 | 12.64 | 12.43 | 170.38 | 160.93 |
| config | 932.99 | 916.12 | 18.36 | 16.08 | 348.17 | 348.63 |
| archive | 379.25 | 295.31 | 123.12 | 58.66 | 197.23 | 170.55 |
| pack | 518.64 | 454.90 | 26.92 | 10.93 | 2,029.69 | 1,503.35 |

### Lua workloads

| Probe | Main ms | Dev ms | Change | Checksum |
| --- | ---: | ---: | ---: | ---: |
| arithmetic | 0.161 | 0.161 | -0.6% | 1097952912 |
| hash | 2.225 | 2.256 | +1.4% | 249328651 |
| convar | 7.320 | 7.229 | -1.3% | 600000 |
| state | 2.345 | 2.301 | -1.9% | 25000 |
| simulation | 1.211 | 1.192 | -1.6% | 1420646235 |
| named | 0.930 | 0.918 | -1.2% | 735157013 |
| hashed | 1.038 | 1.048 | +1.0% | 735157513 |
| registry | 42.68 | 23.18 | -45.7% | 155000 |
| kvp | 4.667 | 4.579 | -1.9% | 165000 |
| kvpmutation | 14.83 | 14.28 | -3.8% | 2001000 |
| kvpscan | 3.669 | 3.700 | +0.9% | 1493693568 |
| files | 290.23 | 293.81 | +1.2% | 22000 |
| password | 308.98 | 307.70 | -0.4% | 3 |

### HTTP status requests

| Connection / workers | Main req/s | Dev req/s | Change | Main p95 ms | Dev p95 ms | Change |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| keep alive/1 | 5,177.26 | 5,157.67 | -0.4% | 0.224 | 0.225 | +0.5% |
| keep alive/8 | 6,432.08 | 6,453.55 | +0.3% | 2.355 | 2.317 | -1.6% |
| keep alive/32 | 5,864.78 | 5,839.97 | -0.4% | 11.08 | 11.03 | -0.4% |
| new tcp/1 | 237.31 | 236.47 | -0.4% | 15.85 | 15.86 | +0.0% |
| new tcp/8 | 3,645.44 | 3,341.80 | -8.3% | 3.151 | 3.161 | +0.3% |
| new tcp/32 | 3,498.71 | 3,520.99 | +0.6% | 14.18 | 13.93 | -1.8% |

### Existing startup and download benchmark

| Fixture | Metric | Main ms | Dev ms | Change |
| --- | ---: | ---: | ---: | ---: |
| empty | ready | 93.76 | 81.17 | -13.4% |
| discover32 | ready | 106.97 | 99.31 | -7.2% |
| start32 | ready | 260.75 | 111.67 | -57.2% |
| server_only32 | ready | 256.53 | 100.48 | -60.8% |
| start1 | ready | 94.03 | 85.17 | -9.4% |
| one_script | ready | 99.44 | 88.59 | -10.9% |
| many_scripts | ready | 123.34 | 114.34 | -7.3% |
| one_stream | ready | 92.85 | 85.58 | -7.8% |
| one_stream | download | 82.03 | 102.11 | +24.5% |
| many_streams | ready | 99.99 | 86.73 | -13.3% |
| many_streams | download | 100.17 | 85.38 | -14.8% |

### Existing scheduler benchmark

| Fixture | Metric | Main | Dev | Change |
| --- | ---: | ---: | ---: | ---: |
| cancel | setup_ms | 23.00 | 26.00 | +13.0% |
| cancel | cancel_ms | 4.000 | 4.000 | +0.0% |
| sleeping | setup_ms | 24.00 | 23.00 | -4.2% |
| sleeping | cycles | 116,801,948.00 | 116,912,995.00 | +0.1% |
| empty | setup_ms | 0 | 0 | timer resolution |
| empty | cycles | 114,051,535.00 | 112,964,984.00 | -1.0% |
| active | setup_ms | 0 | 0 | timer resolution |
| active | cycles | 1,961,497,744.00 | 1,967,455,625.00 | +0.3% |

### Repeated controls

| Fixture | Metric | Main ms | Dev ms | Change |
| --- | ---: | ---: | ---: | ---: |
| empty | ready | 83.92 | 84.68 | +0.9% |
| server_only32 | ready | 219.60 | 103.24 | -53.0% |
| many_scripts | ready | 115.21 | 117.45 | +1.9% |
| one_stream | ready | 92.59 | 84.91 | -8.3% |
| one_stream | download | 68.97 | 85.76 | +24.3% |
| start1 | ready | 96.00 | 84.22 | -12.3% |
| many_streams | ready | 92.92 | 86.89 | -6.5% |
| many_streams | download | 89.74 | 95.40 | +6.3% |
| one_script | ready | 91.94 | 90.59 | -1.5% |
| discover32 | ready | 102.83 | 99.81 | -2.9% |
| start32 | ready | 244.62 | 127.80 | -47.8% |
| 10,000 timers | setup | 31.00 | 29.00 | -6.5% |
| 10,000 timers | cancel | 4.000 | 4.000 | +0.0% |

### Additional download and connection checks

| Warm pack | Main ms | Dev ms | Change |
| --- | ---: | ---: | ---: |
| one_stream | 69.66 | 60.43 | -13.2% |
| many_streams | 110.94 | 120.36 | +8.5% |

Each pack was generated first by one build and then in another directory by the other build. Each measured pair used the same files on disk. Each pack served 16 alternating pairs, giving 32 download trials per release and workload. Every trial started a new server and checked every file hash.

| Fresh connections, requests per worker | Main req/s | Dev req/s | Change | Main p95 ms | Dev p95 ms | Change |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 40 | 3,009.99 | 3,134.35 | +4.1% | 3.292 | 3.361 | +2.1% |
| 200 | 3,526.92 | 3,473.79 | -1.5% | 3.263 | 3.319 | +1.7% |

The TCP follow-up used eight workers, twelve alternating trials per launch and both launch orders. It used the same Lua fixtures and HTTP client as the standard suite. These samples are separate from the main tables.

### File reads in isolation

The supplemental `source-isolated.json` measures the two versions of `read_source` compiled together with `rustc -O` and the release `anyhow` library. The harness read a regular file containing spaces with a 1 MiB source limit, checked the returned bytes, passed each result through `black_box` and alternated the functions for 16 rounds. It discarded the first round and measured 1,100 reads per round for the smaller files and 160 at the limit.

| Bytes | Main ns/read | Dev ns/read | Main buffer capacity | Dev buffer capacity |
| ---: | ---: | ---: | ---: | ---: |
| 256 | 63,635 | 56,938 | 512 | 256 |
| 65,559 | 93,137 | 72,524 | 131,072 | 65,559 |
| 1,048,576 | 645,096 | 378,478 | 2,097,152 | 1,048,576 |

### Scope and correctness

Resources with server or shared scripts, server exports, the monitor or a Node or managed host keep their Lua VM. Other resources keep their lifecycle and client packages without a private VM. The idle check preserves profiling, Node and managed ticks. Enumeration retains earlier indices until a new count after refresh. Event dispatch takes shared snapshots of both route lists. Cancellation leaves markers in the immediate queue and compacts them in batches. Recursive globbing reuses listings within one traversal and still charges for every visit. Source reads retain their byte limits. The client response reuses serialized stream metadata and retains live file server mappings. Worker ranges target similar byte counts and each worker streams into the pack using a 512 KiB buffer. RPF creation reserves the final size and releases inputs as it copies them.

Formatting and Clippy passed. Debug and release each passed 409 tests with 65 ignored. The first debug run with the new tests reported a watchdog warning at 151 ms during concurrent compilation. The full rerun and three isolated watchdog tests passed with the same 150 ms threshold. The Node and managed filters passed 14 and 3 tests respectively when run serially with ignored tests included. The local native smoke emitted 63 value records. Six Python comparator tests passed and the inventory verified 385 native hashes, 4 aliases and 78 RPC entries. This run made no new claim of stock parity.

The `base-all`, `base-runtime`, `*-config` and `*-cpu_native` files retain the exploratory measurements. The targeted table uses only `paired.json`. The standard Lua and HTTP tables pool the six `pair*-runtime` and `reverse*-runtime` files.

### Reproduce the resource tests

To reproduce, build both revisions on the same host with `cargo build --release --locked`. Save each `target/release/fxserver-rust.exe` under the corresponding name below. Run the scripts from the optimized checkout, with other load kept as stable as possible.

```powershell
python -B tools/resource_performance.py paired.json baseline.exe candidate.exe --rounds 7
python -B tools/startup_stream_benchmark.py baseline.exe base-startup.json
python -B tools/startup_stream_benchmark.py candidate.exe after-startup.json
python -B tools/timer_benchmark.py baseline.exe candidate.exe timer.json
python -B tools/resource_performance.py controls baseline.exe candidate.exe --controls
python -B tools/resource_performance.py warm-downloads.json baseline.exe candidate.exe --downloads
python -B tools/resource_performance.py sustained.json baseline.exe candidate.exe --sustained
python -B tools/rust_pair_benchmark.py tcp-forward.json baseline.exe candidate.exe --tcp-control
python -B tools/rust_pair_benchmark.py tcp-reverse.json candidate.exe baseline.exe --tcp-control
1..3 | ForEach-Object {
    python -B tools/rust_pair_benchmark.py "forward-$_.json" baseline.exe candidate.exe
    python -B tools/rust_pair_benchmark.py "reverse-$_.json" candidate.exe baseline.exe
}
```

## Earlier measurements

Historical runs use older revisions and workloads. See the [original benchmark log](https://github.com/Pandatean/FxServer-Rust/blob/63d34b2a2430a656f41d016026d2d321d38b86ff/docs/benchmarks.md), [streaming tests](https://github.com/Pandatean/FxServer-Rust/blob/63d34b2a2430a656f41d016026d2d321d38b86ff/docs/streaming-benchmark.md), [benchmark audit](https://github.com/Pandatean/FxServer-Rust/blob/63d34b2a2430a656f41d016026d2d321d38b86ff/docs/readme-benchmark-audit.md) and [full report archive](https://github.com/Pandatean/FxServer-Rust/tree/63d34b2a2430a656f41d016026d2d321d38b86ff/docs/).
