# FXServer 38781 vs FxServer-Rust

On December 12, 2026, Rust took less time on **16 of 18 Lua workloads in both launch orders** on one Windows machine. The clearest practical gains included reading stored values, reading configuration and loading small resource files. The registry workload was slower on Rust. Password verification changed direction with launch order.

These tests measure local script batches and HTTP status requests. They do not measure in-game FPS, player capacity, voice quality or OneSync latency. Both builds ran on the same Intel Core i7-13700H. An existing local server stayed running. Results include background activity, log delivery, OS scheduling and cache effects.

## Lua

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

## HTTP status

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

## Reproduce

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
