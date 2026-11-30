# FXServer performance benchmarks


On the Windows release builds, repeated `GetHashKey()` lookups ran
**1.73× faster** after the optimization. `GetResourceState()` lookups for the
calling resource ran **1.82× faster**. Both also had lower median times than
the original FXServer for those workloads. See the HTTP results below for
the independent status-path measurements.

The reference was the official **FXServer Windows build 38781**. The Rust
release builds were `1de0afa` before the changes and `380ff48` after them,
both built with `cargo build --release --locked` using rustc 1.100.1.
The host was an Intel Core i7-13700H (14 cores, 20 logical processors) running
Windows 11 Pro build 26300 with a Python 3.12.10 loopback client. The
[benchmark runner](../tools/server_benchmark.py) was identical for all four
campaigns. Each Rust build ran twice, once in each server launch order.
HTTP trials also alternated which server went first.

### Lua native workloads

Each batch ran **25,000 operations** inside a startup Lua script. Each Rust
build ran 18 measured batches per workload and the original server ran 36,
after warm-up. This produced **5.4 million timed native calls** and
**1.8 million arithmetic iterations**. The checksums matched across all
four campaigns. The harness measures wall-clock intervals between
console markers. Console delivery and host scheduling are most noticeable
for the sub-millisecond arithmetic batch. The Rust runtime kept its
regular instruction limit active.

| Workload | FXServer 38781 (ms) | Rust before (ms) | Rust optimized (ms) |
| --- | ---: | ---: | ---: |
| Integer arithmetic and modulo | 0.195 | 0.297 | 0.295 |
| `GetHashKey()` with repeated model names | 2.916 | 4.576 | 2.650 |
| `GetConvarInt()` with a decimal prefix | 10.316 | 6.545 | 7.005 |
| `GetResourceState()` for the calling resource | 4.039 | 5.117 | 2.813 |

The optimized `GetHashKey()` was **1.10× faster** than FXServer for the
repeated-name workload. It caches converted Lua strings with a bounded
per-VM table. `GetResourceState()` was **1.44× faster** than FXServer for
self-lookups. The owning VM reads a synchronized Lua slot and cross-resource
lookups use the shared registry. These measurements cover repeated hash
inputs and the own-resource state path.

A separate live run at the optimized revision matched all 16 edge-probe
results against FXServer, including conversion side effects, signed hashes,
embedded NUL bytes and case-sensitive resource names. A later Windows audit
matched all 23 checked-in scenarios with equivalent registries.
[Compatibility status](native-compatibility.md)

### HTTP status

The client made **114,688 measured GET requests** to `/dynamic.json`.
All returned HTTP 200. Each row uses 14 trials per Rust build and 28 for
FXServer after warm-up. Throughput is the median across trials. Latencies
are medians of the per-trial p50 and p95 values. The checked status fields
agreed. The payload was 126 bytes on FXServer and
109 bytes on Rust.

| Connection mode | Workers | FXServer req/s | Rust before req/s | Rust optimized req/s | FXServer p50 / p95 (ms) | Rust before p50 / p95 (ms) | Rust optimized p50 / p95 (ms) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Keep-alive requested | 1 | 542 | 6,506 | 6,517 | 0.146 / 14.583 | 0.060 / 0.131 | 0.059 / 0.139 |
| Keep-alive requested | 8 | 5,824 | 12,798 | 7,625 | 0.709 / 2.353 | 0.463 / 1.160 | 0.906 / 2.195 |
| Keep-alive requested | 32 | 7,697 | 10,083 | 8,115 | 3.055 / 9.126 | 2.346 / 6.910 | 2.839 / 8.372 |
| New TCP per request | 1 | 94 | 91 | 94 | 14.891 / 16.222 | 15.026 / 16.210 | 14.979 / 16.209 |
| New TCP per request | 8 | 4,250 | 4,504 | 3,290 | 1.258 / 2.133 | 1.265 / 2.054 | 1.369 / 2.220 |
| New TCP per request | 32 | 4,487 | 5,898 | 3,890 | 6.409 / 11.215 | 5.009 / 8.573 | 7.040 / 12.041 |

The optimized build was ahead of stock in the three keep-alive medians.
In the median one-worker keep-alive trial, FXServer marked 32 of 192
responses to close, while both Rust builds marked zero. The optimized
build's concurrent HTTP throughput was lower than the baseline in this
run. These trials measured that difference without isolating its cause.
The measured scope covers loopback HTTP status requests and Lua startup
scripts.

### Reproduce on Windows

Build each Rust revision in its own checkout and set
`CFX_BENCH_LICENSE_KEY` in the process environment to an FXServer
registration key. Run the command pair once per Rust binary. Use
`--reverse-order` to reverse server launch order.

```powershell
cargo build --release --locked
python -B tools/server_benchmark.py --stock C:\path\to\FXServer.exe --rust C:\path\to\fxserver-rust.exe --output benchmark.json
python -B tools/server_benchmark.py --stock C:\path\to\FXServer.exe --rust C:\path\to\fxserver-rust.exe --output benchmark-reverse.json --reverse-order
```

The runner creates temporary loopback servers and identical Lua workloads.
The JSON files contain the individual samples.


### Regression benchmark after the native compatibility batch

The release build on `native/parity-roadmap` was benchmarked after integration
with `999ebe2`. The Lua workload, sampling protocol, and Windows setup above
were reused. Both branch and stock returned a 127-byte status payload.
A separate same-order run measured the earlier Rust baseline `8b5860a`.
Together these runs measured **57,344 HTTP requests**
and **2.7 million native calls**. All workload checksums matched.

| Lua workload (median per 25,000 operations) | FXServer (ms) | Earlier Rust (ms) | Integrated Rust (ms) |
| --- | ---: | ---: | ---: |
| Integer arithmetic and modulo | 0.159 | 0.301 | 0.295 |
| `GetHashKey()` with repeated model names | 2.867 | 2.603 | 2.531 |
| `GetConvarInt()` with a decimal prefix | 10.116 | 6.952 | 7.777 |
| `GetResourceState()` for the calling resource | 3.917 | 2.703 | 2.616 |

| Connection mode | Workers | FXServer req/s | Integrated Rust req/s | FXServer / Rust p95 (ms) |
| --- | ---: | ---: | ---: | ---: |
| Keep-alive requested | 1 | 694 | 6,316 | 14.505 / 0.141 |
| Keep-alive requested | 8 | 10,767 | 14,534 | 1.610 / 1.000 |
| Keep-alive requested | 32 | 10,750 | 12,810 | 6.542 / 4.832 |
| New TCP per request | 1 | 155 | 139 | 15.869 / 16.145 |
| New TCP per request | 8 | 4,547 | 4,316 | 2.216 / 2.264 |
| New TCP per request | 32 | 4,535 | 5,516 | 9.276 / 8.948 |

The integrated build beat FXServer in the three timed native workloads.
FXServer led in arithmetic and new TCP connections at one and eight workers.
HTTP throughput is the median of seven trials per condition. Lua timings
are medians of nine measured batches. This benchmark covers the existing
native workloads and loopback HTTP status. The new native bindings and
live client sessions have separate performance requirements.
