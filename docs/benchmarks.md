# FXServer performance benchmarks

## Concurrent HTTP regression investigation

The earlier [Ryzen 5 5500 repeat](#repeat-benchmark-on-the-same-windows-host)
measured 3.6% and 4.1% lower keep-alive throughput with 8 and 32 workers.
The December 6, 2026 investigation rebuilt `380ff48`, `ee136a2` and the
runtime on `21c56358d` with `cargo build --release --locked` and
rustc 1.100.1. Measurements used Windows 11 Pro build 26300, an Intel
Core i7-13700H with 20 logical processors and CPython 3.12.10 over
IPv4 loopback. The Rust runtimes used the same status configuration.
Local FiveM sessions and OneSync were disabled.

### Original HTTP workload

The runner uses `GET /dynamic.json`, with 192, 40 and 16 requests per
worker at 1, 8 and 32 workers, respectively. It runs seven measured trials
per configuration, alternating the selected server on successive trials,
then repeats with the server launch order reversed. The historical pair
completed 57,344 measured requests. The older server produced 109 JSON
bytes with `Content-Length` and the later server produced 127 bytes with
`Transfer-Encoding: chunked`.

Each cell shows the reference and candidate median throughput, followed by
the candidate's relative change. Compare the two launch orders separately.

| Candidate and HTTP mode | Reference launched first | Candidate launched first |
| --- | ---: | ---: |
| `ee136a2`, keep-alive 8 | 14,482 → 14,796 req/s (+2.2%) | 14,165 → 14,970 req/s (+5.7%) |
| `ee136a2`, keep-alive 32 | 14,657 → 14,297 req/s (−2.5%) | 14,221 → 14,141 req/s (−0.6%) |
| `21c56358d`, keep-alive 8 | 15,277 → 13,535 req/s (−11.4%) | 14,704 → 14,496 req/s (−1.4%) |
| `21c56358d`, keep-alive 32 | 14,750 → 14,308 req/s (−3.0%) | 14,499 → 14,393 req/s (−0.7%) |

The earlier drop reproduced at 32 workers on this host. At 8 workers the
short trials improved in both launch orders. At 32 workers p50/p95
changed from 1.519/4.687 to 1.526/4.619 ms in reference-first order, and
from 1.555/4.704 to 1.651/4.582 ms in candidate-first order.

### Controlled response measurements

The CPU runs use the same Python HTTP client with 16 times the requests per
worker on the same connection. The runner reports process CPU time per
request separately for the server (`GetProcessTimes`) and Python client
(`process_time_ns`). These are aggregate user and kernel CPU times.
They include runtime and client overhead beyond the HTTP handler. Windows
reports process CPU time in discrete increments, so small per-request
differences require caution. Windows Performance Recorder returned
`0xc5585011` when enabling its CPU profile on this account. Function-level
samples and system-wide network and scheduling attribution are unavailable.

The separate sustained run of the historical pair showed a drop in both
orders at 8 workers (−1.5% and −2.1%) and 32 workers (−2.3% and −1.8%).
At 32 workers the reference and candidate achieved 15,839 and 15,471
req/s in reference-first order, with server CPU costs of 15.3 and 22.9 µs
per request. Candidate-first rates were 15,616 and 15,328 req/s, with
19.1 and 21.0 µs of server CPU per request. The client cost moved from
78.2 to 83.9 µs per request in the first order and was 82.0 µs for both
builds in the second. The short and sustained workloads gave different
results for 8 workers.

The framing control used `ee136a2` and passed the original bytes directly
to `Body::from` in the status handler. The response JSON and
`Connection: keep-alive` header matched byte for byte. The candidate changed
the transfer framing to `Content-Length: 127`. Each order contains seven
trials per concurrency and build. Each two-order control validates 458,752
responses and checks that no response requests connection closure.

| Framing control | Reference launched first | Candidate launched first |
| --- | ---: | ---: |
| 8 workers | 15,781 → 16,292 req/s (+3.2%) | 15,575 → 16,449 req/s (+5.6%) |
| 32 workers | 15,600 → 16,326 req/s (+4.7%) | 15,623 → 16,294 req/s (+4.3%) |

At 32 workers, the median server CPU cost moved from 19.1 to 17.2 µs per
request in both orders. The client cost moved from 83.9 to 82.0 µs.
The 32-worker p95 fell from 4.708 to 4.358 ms and from 4.503 to
4.223 ms. At 8 workers p95 rose from 0.938 to 1.067 ms in the first
order and fell from 1.026 to 0.994 ms in the second.
This control changes framing at both ends, including Python's response
parsing and the Rust server's body adapter and chunk encoder.


The payload control removed only the `iv` field from `ee136a2`'s dynamic
status. Both binaries used chunked framing, and their JSON bodies measured
127 and 109 bytes. At 8 workers shortening the payload changed median
throughput by −0.9% and +0.7% in the two orders. At 32 workers the changes
were +0.3% and +0.5%. The tested size change had a smaller effect than
switching the framing.

### Current release baseline and Lua timings

Against `380ff48`, the current runtime's sustained keep-alive throughput
was lower by 0.8% and 0.3% at 8 workers and 1.2% and 2.3% at 32 workers.
At 32 workers median server CPU changed from 17.2 to 19.1 µs per request
in reference-first order and from 22.9 to 21.0 µs in candidate-first
order. Those CPU readings do not establish an extra current server cost
across both orders. In the shorter standard trials the current runtime's
32-worker p95 was 4.809 and 4.554 ms, against 4.733 ms in both orders
for `380ff48`. Fresh TCP at 32 workers was 7,090 and 7,080 req/s
for the current runtime against 7,091 and 7,068 for the reference.

The diagnostic uses the four startup Lua workloads available in both
historical builds. Each median pools 18 batches of 25,000 operations
from both launch orders. All results matched the listed checksums.

| Lua workload | Checksum | `380ff48` | `ee136a2` | `21c56358d` |
| --- | ---: | ---: | ---: | ---: |
| Arithmetic | 1,097,952,912 | 0.334 ms | 0.294 ms | 0.026 ms |
| Model hashing | 249,328,651 | 2.800 ms | 2.587 ms | 1.552 ms |
| Convar integer reads | 600,000 | 7.175 ms | 8.746 ms | 7.815 ms |
| Resource state | 25,000 | 2.865 ms | 2.720 ms | 2.750 ms |

The reference column is from the current comparison, while the
`ee136a2` column is from the separate historical comparison. The
stock runner still requires `CFX_BENCH_LICENSE_KEY`; no key was
available for this investigation.

### Chunked response prototype

A current-runtime prototype replaced the nested `Body::from(body)` and
`into_data_stream()` adapters with a one-item
`futures_util::stream::iter([Ok::<_, Infallible>(body)])` passed directly
to `Body::from_stream`. It used the already locked version of
`futures-util` and kept all other dependency versions fixed.
Twelve raw response pairs matched after removing `Date`, including
HTTP/1.0, HTTP/1.1, HEAD, a Rockstar Host header, the case-insensitive
status fallback, and other routes. The two sustained launch orders completed
458,752 requests and all four startup Lua checksums matched.

| Prototype metric | Reference launched first | Candidate launched first |
| --- | ---: | ---: |
| 8-worker throughput | 15,589 → 15,699 req/s (+0.7%) | 15,600 → 15,643 req/s (+0.3%) |
| 32-worker throughput | 15,414 → 15,473 req/s (+0.4%) | 15,222 → 15,450 req/s (+1.5%) |
| 32-worker p95 | 4.690 → 4.532 ms | 4.681 → 4.468 ms |
| 32-worker server CPU | 21.0 → 21.0 µs/request | 21.0 → 21.0 µs/request |

The current production handler keeps its stock-compatible framing and
existing adapter. The one-item stream showed small throughput and p95
improvements in this run and no reduction in 32-worker server CPU.
The fixed-length control identifies an end-to-end framing cost under the
benchmark client. The investigation cannot partition that cost among
server encoding, client parsing and operating-system scheduling.

### Reproduction

Build both historical revisions in separate Git worktrees. Run the
diagnostic from a checkout containing `tools/profile_concurrent_http.py`.
Use `--profile-only` for sustained keep-alive and CPU measurements.
Omit it to run the unchanged HTTP matrix first.

```powershell
git worktree add --detach ..\fx-http-old 380ff48
git worktree add --detach ..\fx-http-later ee136a2
cargo build --manifest-path ..\fx-http-old\Cargo.toml --release --locked
cargo build --manifest-path ..\fx-http-later\Cargo.toml --release --locked
python -B tools/profile_concurrent_http.py ..\fx-http-old\target\release\fxserver-rust.exe ..\fx-http-later\target\release\fxserver-rust.exe --output http-history.json
```

For the controls, use rebuilt copies of `ee136a2` as the candidate.
Replace the response's body with `Body::from(body)` directly for the
framing control, and remove only the dynamic JSON `iv` property for the
separate payload control. Rebuild and save each executable under a distinct
name with a distinct SHA-256. Inspect the captured response headers and
JSON as well as throughput and latency. Measurements run over IPv4 loopback
and no Cfx.re registration key is required for these Rust-only commands.

A first profiling attempt hit WinSock error 10048 while repeatedly opening
short-lived connections. The sustained profile uses a single connection
per worker per trial, with more requests per connection. The standard
suite still uses the original trial sizes and connection policy.

## Mixed numeric Lua prototype and transport measurements

Windows release measurements on December 1, 2026 compare stock FXServer 38781 with Rust runtime `b56b1f67f`. The prior Rust runtime was `30d5c33e9`. Lua medians pool 18 measured batches, and HTTP throughput medians pool 14 trials. The table also gives the speed ratio in each launch order.

| Workload | Previous Rust | FXServer | Updated Rust | Pooled ratio | Stock first / Rust first |
| --- | ---: | ---: | ---: | ---: | ---: |
| Mixed Lua arithmetic | 1.203 ms | 2.390 ms | 1.151 ms | 2.08x | 2.21x / 1.96x |
| Three cost-11 bcrypt verifications | 285.896 ms | 301.349 ms | 326.985 ms | 0.92x | 0.96x / 0.92x |
| Fresh TCP, one worker | 83 req/s | 103 req/s | 96 req/s | 0.93x | 0.91x / 0.85x |
| Fresh TCP, 32 workers | 6,260 req/s | 4,090 req/s | 4,379 req/s | 1.07x | 1.01x / 0.95x |

1 of these four targets reached a 1.5x lead in both launch orders. Ratios divide stock time by Rust time for Lua and Rust throughput by stock throughput for HTTP.

The Lua prototype predecodes a bounded straight-line loop over supported numeric and bitwise operations. Raw field reads and original numeric math functions are resolved once per chunk. Guard misses exit at the original instruction, with the original instruction count and loop state. The original source, Lua budget and benchmark checksums were preserved. The before/after campaign also reran both KVP flush cases, populated-store misses and explicit and implicit native dispatch.

In alternating Rust-only trials, the first predecoded executor measured 0.982 ms versus a 1.167 ms baseline. Hoisting numeric call identity checks reduced the next three-way pilot to 0.877 ms versus a 1.150 ms baseline. In a separate alternating trial, reciprocal remainder reduced the previous prototype from 1.068 to 0.932 ms. These are Rust-only interpreter pilots with 24 measured batches per launch and 10 alternating launches per binary. The stock-facing table uses the final build and the full runner.

The bcrypt agent measured full cost-11 verification on two pinned P-cores. The Rust kernel medians for the benchmark vector were 88.792 and 91.191 ms per call. Windows accounted 255.700 and 263.940 million thread cycles. The test verified all 54 calls across the benchmark vector, binary inputs and a 72-byte vector with different salts. Every vector rejected a wrong password. WPR trace startup was denied, so the diagnostic does not establish hardware-counter or stock-side attribution. The canonical benchmark still calls the same synchronous verifier.

The TCP agent's separate Rust-only runs measured 74.92 req/s at one worker and 3,867.50 req/s at 32 with the original client. All 4,928 HTTP responses passed validation and closed. A passive loopback listener with no accept calls reproduced the one-worker delay. In an explicit nonblocking diagnostic, the select readiness wait p95 was 0.034 ms, followed by 15.492 ms from readiness through SO_ERROR. At 32 workers these p95 values were 0.785 and 0.0032 ms with four passive listeners. The passive setup sent no HTTP, and a single passive listener hit connection refusal under 32-worker load. Windows denied WPR and Winsock AFD tracing under the current account, so the diagnosis cannot separate Winsock and thread scheduling. These diagnostics are separate from the stock comparison.

The full benchmark measured 57,344 HTTP requests per build comparison. The table pools per-trial percentiles. Console delivery and host scheduling affect short timings.

The final mixed Lua benchmark exceeded 1.5x in both launch orders.
The earlier prototype without reciprocal remainder measured 1.27x and
2.06x in the same runner. Absolute timings varied across campaigns,
including on the unmodified stock binary. The matched final ratios
describe those two trials on this host. The separately alternated
Rust-only runs above estimate the effect of the implementation itself.

All eleven live mixed Lua cases matched FXServer, covering descending
loops, overflow, floating-point fallback and replacement of math
functions or table lookups. The internal differential test compared
numeric locals and source positions at count hooks, plus a case that
replaces and restores the math function from a hook.

| Lua workload (ms) | Previous Rust | FXServer | Rust | Checksum |
| --- | ---: | ---: | ---: | ---: |
| full / arithmetic | 0.022 | 0.319 | 0.052 | 1097952912 |
| full / hash | 1.289 | 4.401 | 1.857 | 249328651 |
| full / convar | 7.752 | 17.396 | 9.464 | 600000 |
| full / state | 2.447 | 6.214 | 3.414 | 25000 |
| full / simulation | 1.203 | 2.390 | 1.151 | 1420646235 |
| full / named | 0.836 | 1.861 | 1.022 | 735157013 |
| full / hashed | 0.710 | 1.581 | 0.796 | 735157513 |
| full / registry | 25.132 | 48.493 | 34.598 | 155000 |
| full / kvp | 2.971 | 18.734 | 3.699 | 165000 |
| full / kvpmutation | 8.778 | 37.392 | 14.193 | 2001000 |
| full / kvpscan | 2.444 | 5.255 | 3.026 | 1493693568 |
| full / files | 141.122 | 407.688 | 257.831 | 22000 |
| full / password | 285.896 | 301.349 | 326.985 | 3 |
| flush / mutationflush | 10.720 | 21.643 | 11.878 | 2001000 |
| flush / retainedflush | 6.541 | 11.064 | 7.226 | 2001000 |
| misses / absent | 0.295 | 1.396 | 0.409 | 0 |
| dispatch / plain | 0.403 | 0.818 | 0.478 | 48000 |
| dispatch / typed | 0.419 | 0.807 | 0.486 | 48000 |

| HTTP mode / workers | Previous Rust req/s | FXServer req/s | Rust req/s | FXServer p50 / p95 (ms) | Rust p50 / p95 (ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| keep_alive/1 | 4,644 | 492 | 5,468 | 0.290 / 13.804 | 0.143 / 0.249 |
| keep_alive/8 | 13,879 | 6,100 | 8,356 | 0.892 / 2.558 | 0.781 / 1.877 |
| keep_alive/32 | 13,596 | 6,162 | 7,230 | 3.861 / 10.800 | 3.201 / 9.448 |
| new_tcp/1 | 83 | 103 | 96 | 14.279 / 16.045 | 14.722 / 16.088 |
| new_tcp/8 | 4,438 | 3,609 | 3,593 | 1.604 / 2.462 | 1.657 / 2.747 |
| new_tcp/32 | 6,260 | 4,090 | 4,379 | 6.380 / 10.498 | 6.360 / 10.739 |

## Integer loop batching and connection experiments

Windows FXServer 38781 and Rust release `30d5c33e9` ran on the same host. The previous Rust runtime was `96e232521`. Lua timings are medians of 18 measured startup batches per runtime. HTTP rates are medians of 14 trials per condition. Both launch orders are represented.

| Target workload | Previous Rust | FXServer | Updated Rust | Rust speed relative to stock |
| --- | ---: | ---: | ---: | ---: |
| Lua integer arithmetic | 0.462 ms | 0.439 ms | 0.049 ms | 9.05× |
| Mixed Lua arithmetic | 3.419 ms | 2.610 ms | 2.723 ms | 0.96× |
| Three cost-11 bcrypt verifications | 457.230 ms | 365.376 ms | 389.727 ms | 0.94× |
| New TCP, one worker | 359 req/s | 132 req/s | 126 req/s | 0.95× |
| New TCP, 32 workers | 2,613 req/s | 3,043 req/s | 3,082 req/s | 1.01× |

1 of the five workloads reached 1.5× in both launch orders. Ratios use unrounded medians. Each benchmark uses the original instruction budget, bcrypt cost and HTTP connection policy.

| Target | Stock first | Rust first |
| --- | ---: | ---: |
| Lua integer arithmetic | 8.88× | 9.95× |
| Mixed Lua arithmetic | 1.06× | 1.07× |
| Three cost-11 bcrypt verifications | 0.95× | 0.95× |
| New TCP, one worker | 1.05× | 0.92× |
| New TCP, 32 workers | 1.00× | 1.02× |

The integer workload passed the 1.5× threshold in both launch orders.
The mixed arithmetic pooled ratio was 0.96× even though Rust's median was
slightly lower within each order. The sample distributions differed across
orders, so the launch-order medians are listed separately.

The integer loop pilot ran the unchanged arithmetic workload in alternating binary order. The earlier prototype reached 0.125 and 0.122 ms against stock's 0.537 and 0.573 ms in the two launch orders. The final implementation recognizes a bounded multiply, add and positive-constant remainder loop. It charges each executed instruction and resumes ordinary dispatch before the next count hook. The final Lua comparison includes ascending and descending loops, wide integer divisors, wraparound, zero and one iteration, float fallback and metamethod calls.

Four bcrypt candidates preserved the full cost and passed 68 differential checks each. AVX2 gather and vectorized gather took 1,544 to 1,663 ms per three cost-11 calls versus a 534 ms reference. The two scalar scheduling variants improved thread CPU on some runs, while elapsed-time results reversed across pinned cores. The production verifier retains its existing implementation.

The TCP pilot completed 19,712 requests with the original client and 13 matching Lua checksums. Inline dispatch improved the pooled one-worker median from 191 to 209 req/s while falling from 2,136 to 2,098 at 32 workers. ACK frequency tuning lifted the pooled 32-worker median to 2,256 req/s while cutting the one-worker median to 158 req/s. Both apparent gains reversed with trial order. Conditional accept, changes to send and receive buffers, and TCP Fast Open also fell short. The production listener retains the existing HTTP stack.

| Lua suite / workload (ms) | Previous Rust | FXServer | Updated Rust | Checksum |
| --- | ---: | ---: | ---: | ---: |
| full / arithmetic | 0.462 | 0.439 | 0.049 | 1097952912 |
| full / hash | 3.377 | 5.813 | 2.433 | 249328651 |
| full / convar | 18.648 | 21.198 | 13.214 | 600000 |
| full / state | 6.117 | 7.412 | 4.618 | 25000 |
| full / simulation | 3.419 | 2.610 | 2.723 | 1420646235 |
| full / named | 2.249 | 2.875 | 1.454 | 735157013 |
| full / hashed | 1.659 | 2.016 | 1.179 | 735157513 |
| full / registry | 62.553 | 58.176 | 47.378 | 155000 |
| full / kvp | 7.335 | 23.166 | 5.214 | 165000 |
| full / kvpmutation | 29.384 | 48.241 | 24.070 | 2001000 |
| full / kvpscan | 5.594 | 5.894 | 4.243 | 1493693568 |
| full / files | 578.159 | 567.922 | 424.222 | 22000 |
| full / password | 457.230 | 365.376 | 389.727 | 3 |
| flush / mutationflush | 21.005 | 26.677 | 13.785 | 2001000 |
| flush / retainedflush | 11.866 | 13.002 | 8.334 | 2001000 |
| dispatch / plain | 0.623 | 0.987 | 0.525 | 48000 |
| dispatch / typed | 0.685 | 0.950 | 0.577 | 48000 |
| misses / absent | 0.769 | 1.666 | 0.506 | 0 |

| HTTP workers / mode | Previous Rust req/s | FXServer req/s | Updated Rust req/s | FXServer p50 / p95 (ms) | Updated Rust p50 / p95 (ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| keep_alive/1 | 4,077 | 780 | 5,694 | 0.244 / 12.550 | 0.153 / 0.235 |
| keep_alive/8 | 4,439 | 4,779 | 5,633 | 1.348 / 3.435 | 1.190 / 2.682 |
| keep_alive/32 | 3,570 | 4,996 | 5,798 | 5.062 / 13.590 | 4.191 / 11.548 |
| new_tcp/1 | 359 | 132 | 126 | 1.024 / 16.117 | 11.569 / 16.053 |
| new_tcp/8 | 2,747 | 3,189 | 3,029 | 2.328 / 3.533 | 2.291 / 3.486 |
| new_tcp/32 | 2,613 | 3,043 | 3,082 | 9.472 / 15.959 | 9.479 / 15.584 |

Each full build comparison includes 57,344 measured requests. Results include client scheduling, connection establishment and console delivery. Other host activity and experimental builds overlapped part of the baseline campaign. Absolute timing differences between campaigns include that variability. All Lua checksums matched across binaries, runtimes and launch orders.

## Lua fusion and fresh TCP follow-up

Windows FXServer 38781 and Rust release `ffe0bed84` ran on the same host. The previous Rust runtime was `8b0bddd06`. Lua timings are medians of 18 measured startup batches per runtime. HTTP rates are medians of 14 trials per condition. Both launch orders are represented.

| Target workload | Previous Rust | FXServer | Updated Rust | Rust speed relative to stock |
| --- | ---: | ---: | ---: | ---: |
| Lua integer arithmetic | 0.694 ms | 0.433 ms | 0.437 ms | 0.99× |
| Mixed Lua arithmetic | 4.833 ms | 2.961 ms | 2.850 ms | 1.04× |
| Three cost-11 bcrypt verifications | 571.540 ms | 385.929 ms | 414.502 ms | 0.93× |
| New TCP, one worker | 190 req/s | 184 req/s | 167 req/s | 0.91× |
| New TCP, 32 workers | 2,290 req/s | 2,832 req/s | 2,952 req/s | 1.04× |

0 of the five workloads reached 1.5× in both launch orders. Ratios use unrounded medians. Each benchmark uses the original instruction budget, bcrypt cost and HTTP connection policy.

| Target | Stock first | Rust first |
| --- | ---: | ---: |
| Lua integer arithmetic | 0.92× | 1.04× |
| Mixed Lua arithmetic | 1.07× | 1.02× |
| Three cost-11 bcrypt verifications | 0.94× | 0.91× |
| New TCP, one worker | 0.91× | 1.27× |
| New TCP, 32 workers | 1.04× | 1.04× |

The Lua pilot measured the unchanged arithmetic batches in alternating release-binary order. In that run, the integer median fell from 0.336 to 0.294 ms and the mixed median fell from 2.498 to 2.109 ms. The interpreter combines adjacent integer addition and positive-constant remainder when the next instruction would not fire a hook. It can also evaluate numeric calls to the original floor and sqrt functions without a separate C call frame. Tests cover instruction counts and hook boundaries, call and return hooks, dynamic function replacement and number edge cases.

Ten bcrypt S-box layout candidates each matched 68 differential observations. The padded layout took 579.462 ms versus 643.803 ms for three full cost-11 verifications in an initial CPU-pinned pilot. Reversed trial order on the same core yielded 656.746 versus 613.178 ms. The production verifier remains on the existing implementation.

The TCP agent compared direct HTTP/1 serving and contiguous response writes. Direct HTTP/1 measured 219 to 226 and 200 to 202 req/s at one worker, and 1,888 to 1,917 and 2,369 to 2,396 req/s at 32 workers across the two orders. Contiguous writes ran slower in one launch order at one worker and faster in the other. Both candidates increased one-worker p95 in both orders. Direct HTTP/1 matched 12 wire probes with the Date header normalized. The production listener retains the existing HTTP stack.

| Lua suite / workload (ms) | Previous Rust | FXServer | Updated Rust | Checksum |
| --- | ---: | ---: | ---: | ---: |
| full / arithmetic | 0.694 | 0.433 | 0.437 | 1097952912 |
| full / hash | 3.757 | 5.790 | 2.524 | 249328651 |
| full / convar | 22.722 | 22.133 | 13.920 | 600000 |
| full / state | 7.106 | 8.301 | 4.824 | 25000 |
| full / simulation | 4.833 | 2.961 | 2.850 | 1420646235 |
| full / named | 2.333 | 3.128 | 1.506 | 735157013 |
| full / hashed | 2.058 | 2.154 | 1.203 | 735157513 |
| full / registry | 74.103 | 61.857 | 48.398 | 155000 |
| full / kvp | 8.370 | 24.165 | 5.469 | 165000 |
| full / kvpmutation | 37.212 | 50.854 | 25.335 | 2001000 |
| full / kvpscan | 6.277 | 6.679 | 4.493 | 1493693568 |
| full / files | 682.431 | 612.087 | 440.123 | 22000 |
| full / password | 571.540 | 385.929 | 414.502 | 3 |
| flush / mutationflush | 25.232 | 28.081 | 15.414 | 2001000 |
| flush / retainedflush | 12.242 | 13.477 | 8.854 | 2001000 |
| dispatch / plain | 0.806 | 1.129 | 0.598 | 48000 |
| dispatch / typed | 0.817 | 1.087 | 0.618 | 48000 |
| misses / absent | 0.674 | 1.973 | 0.543 | 0 |

| HTTP workers / mode | Previous Rust req/s | FXServer req/s | Updated Rust req/s | FXServer p50 / p95 (ms) | Updated Rust p50 / p95 (ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| keep_alive/1 | 3,510 | 877 | 5,044 | 0.266 / 5.822 | 0.176 / 0.262 |
| keep_alive/8 | 4,582 | 4,813 | 5,716 | 1.331 / 3.422 | 1.149 / 2.722 |
| keep_alive/32 | 4,132 | 4,542 | 5,281 | 5.496 / 14.837 | 4.556 / 12.811 |
| new_tcp/1 | 190 | 184 | 167 | 0.929 / 16.104 | 0.839 / 15.886 |
| new_tcp/8 | 2,349 | 2,790 | 2,906 | 2.560 / 3.722 | 2.471 / 3.729 |
| new_tcp/32 | 2,290 | 2,832 | 2,952 | 10.312 / 17.341 | 9.920 / 16.717 |

Each full build comparison includes 57,344 measured requests. Results include client scheduling, connection establishment and console delivery. Other host activity and experimental builds overlapped part of the baseline campaign. Absolute timing differences between campaigns include that variability. An initial baseline attempt reached the stock startup timeout and was discarded. All Lua checksums matched across binaries, runtimes and launch orders.

The final release matched nine stock Lua math observations, including
integer overflow, negative remainder, dynamic function replacement and
metamethod dispatch. It also matched 114 hash-invocation observations and
13 KVP recovery observations, including all 2,000 retained values.

## Five remaining performance targets

Windows FXServer 38781 and Rust release `e18a98feb` ran on the same host. The previous Rust runtime was `32dfaf9bd`. Lua timings are medians of 18 measured startup batches per runtime. HTTP rates are medians of 14 trials per condition. Both launch orders are represented.

| Target workload | Previous Rust | FXServer | Updated Rust | Rust speed relative to stock |
| --- | ---: | ---: | ---: | ---: |
| Lua integer arithmetic | 0.234 ms | 0.262 ms | 0.241 ms | 1.09× |
| Mixed Lua arithmetic | 2.133 ms | 1.681 ms | 2.026 ms | 0.83× |
| Three cost-11 bcrypt verifications | 345.817 ms | 338.626 ms | 335.387 ms | 1.01× |
| New TCP, one worker | 102 req/s | 102 req/s | 105 req/s | 1.03× |
| New TCP, 32 workers | 3,710 req/s | 2,782 req/s | 2,911 req/s | 1.05× |

0 of the five workloads reached 1.5× in both launch orders. Ratios use unrounded medians. Each benchmark uses the original instruction budget, bcrypt cost and HTTP connection policy.

| Target | Stock first | Rust first |
| --- | ---: | ---: |
| Lua integer arithmetic | 0.98× | 1.11× |
| Mixed Lua arithmetic | 0.82× | 0.84× |
| Three cost-11 bcrypt verifications | 1.03× | 1.03× |
| New TCP, one worker | 0.97× | 0.86× |
| New TCP, 32 workers | 1.07× | 0.98× |

The focused math-library pilot used the standard Lua arithmetic loops in alternating binary order. Reading numeric arguments directly reduced the mixed batch from 2.294 to 2.181 ms in one campaign and from 2.141 to 2.053 ms in a second. A more complex rounding variant reached 2.032 ms in that second campaign. The shipped math routines keep the original rounding operations. The two server executables matched all seven live math checks for types, coercion, limits, signed zero and NaN.

The bcrypt pilot verified the full cost on every call. In one pinned-core comparison, three verifications took 330.442 ms with the existing Rust verifier, 317.321 ms with portable Zig, 365.667 ms with CPU-specific Zig and 319.520 ms with a BMI2 candidate. Each candidate matched 68 differential observations on synthetic inputs. Different trial orders changed their ranking; none established the required lead. Production keeps the existing verifier.

Fresh TCP pilots varied the Tokio runtime, socket backlog and TCP_NODELAY. Across seven repeat trials at one worker, the baseline served 84.3 req/s, a single-thread runtime 96.2 and the maximum backlog 100.9. At 32 workers those rates were 3,409, 3,341 and 3,448 req/s. Increasing the backlog raised 32-worker p95 from 13.634 to 14.972 ms. These Rust-only experiments left the production listener unchanged.

| Lua suite / workload (ms) | Previous Rust | FXServer | Updated Rust | Checksum |
| --- | ---: | ---: | ---: | ---: |
| full / arithmetic | 0.234 | 0.262 | 0.241 | 1097952912 |
| full / hash | 1.595 | 3.754 | 1.546 | 249328651 |
| full / convar | 10.276 | 15.215 | 10.330 | 600000 |
| full / state | 3.485 | 5.551 | 3.475 | 25000 |
| full / simulation | 2.133 | 1.681 | 2.026 | 1420646235 |
| full / named | 1.166 | 1.437 | 1.158 | 735157013 |
| full / hashed | 0.922 | 1.012 | 0.949 | 735157513 |
| full / registry | 36.732 | 43.495 | 35.106 | 155000 |
| full / kvp | 4.334 | 13.829 | 4.348 | 165000 |
| full / kvpmutation | 12.658 | 23.688 | 12.272 | 2001000 |
| full / kvpscan | 3.230 | 4.326 | 3.169 | 1493693568 |
| full / files | 209.767 | 251.557 | 186.939 | 22000 |
| full / password | 345.817 | 338.626 | 335.387 | 3 |
| flush / mutationflush | 13.170 | 24.413 | 13.006 | 2001000 |
| flush / retainedflush | 7.612 | 12.349 | 7.742 | 2001000 |
| dispatch / plain | 0.471 | 0.820 | 0.502 | 48000 |
| dispatch / typed | 0.484 | 0.858 | 0.516 | 48000 |
| focus / insert | 7.797 | 7.415 | 5.657 | 0 |
| focus / delete | 6.438 | 8.698 | 4.967 | 0 |
| focus / absent | 0.617 | 1.155 | 0.508 | 0 |
| misses / absent | 0.406 | 1.705 | 0.412 | 0 |

| HTTP workers / mode | Previous Rust req/s | FXServer req/s | Updated Rust req/s | FXServer p50 / p95 (ms) | Updated Rust p50 / p95 (ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| keep_alive/1 | 4,452 | 637 | 6,594 | 0.194 / 13.516 | 0.094 / 0.217 |
| keep_alive/8 | 7,683 | 6,628 | 9,007 | 0.873 / 2.406 | 0.653 / 1.736 |
| keep_alive/32 | 7,318 | 7,394 | 9,120 | 3.120 / 9.617 | 2.452 / 7.524 |
| new_tcp/1 | 102 | 102 | 105 | 13.465 / 16.293 | 14.311 / 16.321 |
| new_tcp/8 | 2,996 | 2,447 | 2,334 | 2.538 / 4.167 | 2.453 / 3.926 |
| new_tcp/32 | 3,710 | 2,782 | 2,911 | 9.310 / 15.724 | 9.905 / 16.835 |

Each full build comparison includes 57,344 measured requests. Results include client scheduling, connection establishment and console delivery. All Lua checksums matched across binaries, runtimes and launch orders.

The integer arithmetic median rose from 0.234 to 0.241 ms. The mixed
arithmetic median fell from 2.133 to 2.026 ms. Other interpreter pilots
tested reciprocal remainder, deferred stack-base reloads, MSVC forced
inlining and an inline probe for short string table keys. The first three
failed to improve both arithmetic workloads. The table probe's mixed
workload improvement ranged from 0.3% to 4.0% and was comparable to the
variation in its integer control.

All 52 Rust tests passed in debug and release. Stock matched 114 hash
dispatch observations and 13 KVP recovery observations, including
readback of all 2,000 retained values.

## Seven performance targets

Windows release measurements compare Rust runtime `633a8e291` with stock FXServer 38781. Each Lua median pools 18 measured batches across both launch orders. HTTP throughput is the median of 14 trials per condition. The previous Rust binary was built from the runtime at `33714a99a`. The same host ran both binaries. Earlier measurements and work on this host show substantial scheduling variability. Ratios use unrounded medians.

| Target workload | FXServer | Rust | Rust speed relative to stock |
| --- | ---: | ---: | ---: |
| Repeated model hash | 4.260 ms | 1.860 ms | 2.29× |
| 2,000 distinct missing KVP reads, historical fixture | 1.055 ms | 0.518 ms | 2.04× |
| Integer Lua arithmetic | 0.328 ms | 0.275 ms | 1.19× |
| Mixed Lua arithmetic | 1.912 ms | 2.122 ms | 0.90× |
| Three bcrypt verifications at cost 11 | 344.692 ms | 368.543 ms | 0.94× |
| New TCP, one worker | 97 req/s | 96 req/s | 0.98× |
| New TCP, 32 workers | 3,445 req/s | 3,655 req/s | 1.06× |

| Lua batch (ms) | Previous Rust | FXServer | Updated Rust | Checksum |
| --- | ---: | ---: | ---: | ---: |
| full / arithmetic | 0.395 | 0.328 | 0.275 | 1097952912 |
| full / hash | 3.846 | 4.260 | 1.860 | 249328651 |
| full / convar | 10.799 | 17.029 | 10.717 | 600000 |
| full / state | 4.168 | 6.167 | 3.515 | 25000 |
| full / simulation | 2.726 | 1.912 | 2.122 | 1420646235 |
| full / named | 1.216 | 1.693 | 1.239 | 735157013 |
| full / hashed | 0.918 | 1.080 | 0.941 | 735157513 |
| full / registry | 36.594 | 47.427 | 40.801 | 155000 |
| full / kvp | 6.022 | 15.002 | 4.423 | 165000 |
| full / kvpmutation | 12.086 | 27.510 | 13.490 | 2001000 |
| full / kvpscan | 3.368 | 5.087 | 3.248 | 1493693568 |
| full / files | 173.897 | 335.366 | 206.610 | 22000 |
| full / password | 328.061 | 344.692 | 368.543 | 3 |
| focus / insert | 5.822 | 7.271 | 5.527 | 0 |
| focus / delete | 5.211 | 8.075 | 5.111 | 0 |
| focus / absent | 2.132 | 1.055 | 0.518 | 0 |
| misses / absent | 2.013 | 1.560 | 0.395 | 0 |
| flush / mutationflush | 13.357 | 24.794 | 13.180 | 2001000 |
| flush / retainedflush | 8.008 | 12.327 | 8.000 | 2001000 |
| dispatch / plain | 0.488 | 0.902 | 0.526 | 48000 |
| dispatch / typed | 0.488 | 0.932 | 0.560 | 48000 |

The historical miss probe precomputes 2,000 distinct names and opens the database before timing. The new `--kvp-misses` suite also persists 2,000 other integers in the resource before timing. In stock-first and Rust-first order the historical miss speedups were 2.00× and 2.06×. Repeated model hashing reached 2.56× and 1.90×. File reads, registry and mutation medians increased relative to the previous Rust run, while both flush workloads stayed faster than stock.

| Connection mode / workers | Previous Rust req/s | FXServer req/s | Updated Rust req/s | FXServer p50 / p95 (ms) | Rust p50 / p95 (ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| keep_alive/1 | 4,803 | 495 | 5,267 | 0.249 / 15.976 | 0.118 / 0.251 |
| keep_alive/8 | 5,823 | 4,915 | 6,673 | 1.230 / 3.278 | 1.000 / 2.575 |
| keep_alive/32 | 5,812 | 6,559 | 7,275 | 3.507 / 11.065 | 3.151 / 9.626 |
| new_tcp/1 | 243 | 97 | 96 | 12.718 / 23.765 | 12.723 / 23.757 |
| new_tcp/8 | 2,184 | 2,841 | 2,925 | 1.721 / 3.173 | 2.005 / 3.318 |
| new_tcp/32 | 3,361 | 3,445 | 3,655 | 8.006 / 14.052 | 7.501 / 14.023 |

Each full build comparison measured 57,344 requests. Scheduling Axum on a runtime worker and sending a single body frame each produced inconsistent fresh-connection throughput across paired launches. A separate phase probe attributed a median 91.9% of one-worker request time to client connection setup. With 32 workers the median connection share was 52.3%. The production listener, canonical client and host settings were preserved.

The Lua interpreter inlines the common count-only hook path. A regression test verifies the exhaustion boundary across chunks and metamethod execution. Additional computed-goto and whole-program compiler pilots made small or mixed differences. The named hash path consults the bounded cache for ordinary strings and retains Lua conversion when a string metamethod is present. The KVP reader checks cached and pending values before a 32 KiB SQLite membership filter. For databases above the startup seeding limit of 32,768 rows, or with persistent KVP triggers, it falls back to SQLite.

Bcrypt tests used the existing cost-11 vector. Separate single-threaded pilots tried two Rust compiler profiles, CPU-specific compilation and Openwall's implementation compiled with MSVC and Clang. None demonstrated 1.5× over stock. The native still performs a full bcrypt verification per call. [Openwall bcrypt](https://www.openwall.com/crypt/)

All measured Lua checksums matched. The integrated build matched the stock executable on 114 hash-invocation observations and the 13-observation process recovery fixture, including all 2,000 retained keys after forced termination. These Windows startup and loopback measurements do not cover live player sessions.

## KVP mutation reads and flush

Windows release measurements compare the previous Rust build (`49d75df1c`), the optimized build (`130620722`) and stock FXServer 38781. Each Lua median pools nine measured batches per launch order after warm-up.

| Lua workload | Previous Rust (ms) | FXServer (ms) | Updated Rust (ms) |
| --- | ---: | ---: | ---: |
| Write, read, delete and verify, including flush | 11.643 | 17.870 | 10.640 |
| Write and read 2,000 retained integer keys, including flush | 7.362 | 9.512 | 6.515 |
| Markerless integer convar by hash | 0.422 | 0.693 | 0.424 |
| Convar by hash with an integer marker | 0.434 | 0.709 | 0.435 |
| Integer arithmetic | 0.312 | 0.183 | 0.359 |
| Repeated model hash | 2.959 | 2.820 | 2.869 |
| Integer convar | 7.986 | 10.169 | 7.797 |
| Resource state | 2.893 | 3.918 | 2.836 |
| Mixed Lua arithmetic | 2.037 | 1.302 | 2.035 |
| Eight mixed natives by name | 0.934 | 1.129 | 0.939 |
| Eight mixed natives by hash | 0.764 | 0.809 | 0.756 |
| Resource registry | 24.654 | 28.570 | 24.917 |
| Typed KVP reads | 4.424 | 8.959 | 4.268 |
| Write, read, delete and verify | 9.714 | 15.231 | 8.715 |
| Repeated KVP prefix scans | 2.562 | 2.954 | 2.494 |
| Binary file reads | 137.114 | 164.321 | 130.981 |
| Bcrypt verification | 271.894 | 250.164 | 264.645 |

The write/delete loop including flush improved by **8.6%** from the freshly measured Rust baseline. Stock-first Rust medians fell from 11.635 to 10.855 ms and Rust-first medians fell from 11.651 to 10.607 ms. The 2,000 retained keys also flushed faster in both launch orders. Every flush batch yielded 2,001,000. Short mutations reuse the key buffer. Reads of the last successfully appended journal record can use its existing bytes, including the deletion marker. Integer writes encode the same MessagePack representation in a five-byte stack buffer. The journal still receives each record before the native returns. Both servers matched all 13 recovery observations, including independent readback of all 2,000 retained keys following process termination.

The full suite measured 57,344 loopback requests per build comparison. The HTTP table reports medians of 14 trials per runtime and condition. The standard release and stock runs used the same host and inputs. Some build and verification activity overlapped the baseline full suite; small differences outside the isolated flush workloads can include scheduling noise. All Lua checksums matched.

| Mode/workers | FXServer req/s | Rust req/s | FXServer p50 / p95 (ms) | Rust p50 / p95 (ms) |
| --- | ---: | ---: | ---: | ---: |
| keep_alive/1 | 553 | 6,458 | 0.307 / 13.830 | 0.057 / 0.112 |
| keep_alive/8 | 7,584 | 14,523 | 0.531 / 1.625 | 0.441 / 1.029 |
| keep_alive/32 | 10,483 | 14,123 | 2.092 / 6.802 | 1.643 / 4.547 |
| new_tcp/1 | 83 | 78 | 14.295 / 25.411 | 14.994 / 25.181 |
| new_tcp/8 | 4,023 | 5,810 | 1.132 / 1.965 | 1.113 / 1.896 |
| new_tcp/32 | 6,574 | 6,082 | 4.473 / 7.378 | 4.294 / 7.233 |

## Flush with 2,000 retained keys

The previous Rust build (`18761fb22`) and the journal-flush build (`8ca2e8350`) ran on the same Windows host against FXServer 38781. Each median pools nine measured batches per launch order after warm-up.

| Lua workload | Previous Rust (ms) | FXServer (ms) | Updated Rust (ms) |
| --- | ---: | ---: | ---: |
| Write, read, delete and verify, including flush | 11.121 | 18.241 | 11.704 |
| Write and read 2,000 retained integer keys, including flush | 13.935 | 9.706 | 7.421 |
| Markerless integer convar by hash | 0.442 | 0.698 | 0.421 |
| Convar by hash with an integer marker | 0.445 | 0.706 | 0.427 |
| Integer arithmetic | 0.328 | 0.173 | 0.306 |
| Repeated model hash | 3.107 | 2.901 | 2.957 |
| Integer convar | 8.348 | 10.264 | 8.004 |
| Resource state | 2.947 | 3.956 | 3.087 |
| Mixed Lua arithmetic | 2.063 | 1.279 | 1.998 |
| Eight mixed natives by name | 0.996 | 1.134 | 0.965 |
| Eight mixed natives by hash | 0.767 | 0.763 | 0.759 |
| Resource registry | 25.907 | 30.014 | 24.929 |
| Typed KVP reads | 4.632 | 10.597 | 4.229 |
| Write, read, delete and verify | 9.600 | 16.378 | 9.527 |
| Repeated KVP prefix scans | 2.639 | 2.905 | 2.556 |
| Binary file reads | 137.947 | 177.559 | 140.391 |
| Bcrypt verification | 280.170 | 281.262 | 271.084 |

Stock-first medians for retained keys were 9.697 ms on stock and 7.417 ms on Rust. With Rust first, they were 9.715 ms and 7.426 ms. All workloads matched checksums. Both flush workloads returned 2,001,000. The updated build took 47% less time than the previous Rust build on retained keys. The write/delete loop including flush rose from 11.121 to 11.704 ms. A flush now synchronizes the recovery file. SQLite incorporation can still be paid by the next checkpoint, synchronous write, shutdown or recovery. The timed interval ends after flush returns.

Each full comparison issued 57,344 measured requests. Rates and per-trial percentiles are medians of 14 trials per condition. Background development checks overlapped portions of the baseline full run. The focused flush campaigns ran separately.

| Mode/workers | FXServer req/s | Rust req/s | FXServer p50 / p95 (ms) | Rust p50 / p95 (ms) |
| --- | ---: | ---: | ---: | ---: |
| keep_alive/1 | 438 | 6,504 | 0.343 / 16.009 | 0.066 / 0.256 |
| keep_alive/8 | 7,782 | 12,695 | 0.605 / 1.982 | 0.481 / 1.266 |
| keep_alive/32 | 10,595 | 13,200 | 2.200 / 6.731 | 1.798 / 4.899 |
| new_tcp/1 | 78 | 76 | 14.555 / 26.152 | 15.072 / 26.230 |
| new_tcp/8 | 4,021 | 5,057 | 1.182 / 2.028 | 1.111 / 1.914 |
| new_tcp/32 | 5,851 | 6,162 | 4.907 / 8.258 | 4.712 / 8.013 |

## No-sync KVP writes and deletes

On November 30, 2026, the baseline Rust release (`28522e1bc`, runtime
`19cd2b629`) and updated release (`c09087dbe`) each ran against Windows
FXServer 38781 on the same Intel Core i7-13700H. The default 13 workloads
and HTTP trials used the same inputs as the previous run. Each Lua median
pools nine measured batches per launch order after warm-up. The benchmark
times delivery of console markers around each Lua loop.

| Lua batch | Previous Rust (ms) | FXServer (ms) | Updated Rust (ms) | Checksum |
| --- | ---: | ---: | ---: | ---: |
| Integer arithmetic | 0.351 | 0.201 | 0.335 | 1097952912 |
| Repeated model hash | 3.467 | 2.892 | 3.158 | 249328651 |
| Decimal-prefix integer convar | 8.570 | 10.442 | 8.271 | 600000 |
| Own-resource state | 3.068 | 4.087 | 3.007 | 25000 |
| Mixed Lua arithmetic | 2.202 | 1.338 | 2.064 | 1420646235 |
| Eight mixed natives by name | 1.017 | 1.154 | 0.964 | 735157013 |
| Eight mixed natives by hash with markers | 0.764 | 0.796 | 0.770 | 735157513 |
| Resource registry, paths and metadata | 24.680 | 30.765 | 25.691 | 155000 |
| Typed KVP reads | 4.375 | 9.690 | 4.346 | 165000 |
| No-sync write, read, delete and verify | 67.177 | 16.301 | 9.683 | 2001000 |
| Repeated KVP prefix scans | 2.738 | 3.089 | 2.696 | 1493693568 |
| Binary resource file reads | 137.724 | 177.742 | 137.296 | 22000 |
| Bcrypt verification | 295.586 | 288.073 | 282.733 | 3 |

The original mutation loop cycles over 32 keys for 2,000 iterations.
Stock-first medians were 21.405 ms on FXServer and 9.612 ms on Rust.
Rust-first medians were 16.123 ms and 9.818 ms respectively. Every
measured batch returned 2,001,000. The older Rust release committed each
no-sync operation separately to SQLite. The new release appends records
to an OS-backed journal and commits the final value or deletion for each
pending key in batches. [Storage and recovery](native-compatibility.md#resource-key-value-storage)

| Focused workload, 2,000 iterations | Previous Rust (ms) | FXServer (ms) | Updated Rust (ms) |
| --- | ---: | ---: | ---: |
| Insert 2,000 distinct integers, no sync | 36.013 | 5.519 | 4.339 |
| Delete 2,000 prepopulated integers, no sync | 25.895 | 5.970 | 3.753 |
| Read 2,000 distinct absent keys | 1.588 | 0.813 | 1.592 |
| Original mutation loop plus final flush | 56.845 | 17.583 | 10.842 |
| Write and read 2,000 retained integer keys plus final flush | 39.090 | 9.378 | 13.282 |
| Markerless integer convar by hash | 0.414 | 0.726 | 0.437 |
| Same convar with an integer marker | 0.433 | 0.733 | 0.449 |

The isolated insert and delete probes used the [previous audit's setup](#performance-investigation-after-the-kvp-changes)
and verified all 2,000 keys after timing. In the two `--kvp-flush` cases,
the timer includes `FlushResourceKvp()` after the loop. Both cases returned
2,001,000 across both builds and both launch orders. Leaving all 2,000
keys present costs more at the Rust checkpoint, and stock led by 1.42×
on that workload. Stock also led on absent reads. The mixed marked
dispatch and registry medians increased slightly relative to the previous
Rust binary. Console delivery and host scheduling contribute to these timings.

Each full build comparison measured 57,344 loopback HTTP requests. The
table pools 14 trials per condition and reports medians of per-trial
throughput and percentiles. Response bodies were 126 bytes on Rust and
126–127 bytes on stock.

| Connection mode / workers | Previous Rust req/s | FXServer req/s | Updated Rust req/s | FXServer p50 / p95 (ms) | Updated Rust p50 / p95 (ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Keep-alive / 1 | 6,977 | 440 | 5,354 | 0.365 / 18.134 | 0.071 / 0.248 |
| Keep-alive / 8 | 14,322 | 7,808 | 14,362 | 0.531 / 1.734 | 0.425 / 0.991 |
| Keep-alive / 32 | 12,520 | 10,482 | 13,609 | 2.203 / 6.751 | 1.699 / 4.911 |
| New TCP / 1 | 81 | 83 | 80 | 14.542 / 23.977 | 14.731 / 24.303 |
| New TCP / 8 | 4,029 | 4,217 | 4,507 | 1.162 / 2.224 | 1.093 / 1.938 |
| New TCP / 32 | 6,332 | 6,089 | 6,385 | 4.803 / 8.061 | 4.505 / 7.679 |

Use the [README commands](../README.md#performance-benchmark) for the
standard suite, the flush-inclusive workloads and the dispatch control.

## Markerless Citizen.InvokeNative

The focused workload calls `Citizen.InvokeNative(0x935C0AB2, name, 0)`
2,000 times per batch. The convar contains `24units`. A second workload
adds a cached `Citizen.ResultAsInteger()` and otherwise runs the same loop.
All measured batches produced 48,000 on Windows FXServer 38781 and both
Rust releases. The baseline release was built from `308e36a67` and the
updated release from `19cd2b629` on the same Intel Core i7-13700H host.

| Workload | Previous Rust (ms) | FXServer (ms) | Updated Rust (ms) |
| --- | ---: | ---: | ---: |
| Implicit result | 3.093 | 0.714 | 0.421 |
| Explicit integer result | 0.437 | 0.721 | 0.414 |

Each median pools nine measured batches per launch order after warm-up.
For the markerless call, stock-first medians were 0.722 ms on FXServer and
0.430 ms on Rust. Rust-first medians were 0.704 ms and 0.418 ms respectively.
The timer includes delivery of the two console messages around each loop.
These measurements cover the integer convar workload. The separate
[compatibility probes](native-compatibility.md#startup-native-hash-dispatch)
also exercise other argument and result types.

The full benchmark used the same 13 workloads as the preceding KVP
benchmark. Checksums matched across both release builds, FXServer and
both launch orders. The following medians are milliseconds per batch.

| Lua workload | Previous Rust | FXServer | Updated Rust | Checksum |
| --- | ---: | ---: | ---: | ---: |
| Integer arithmetic | 0.292 | 0.211 | 0.330 | 1097952912 |
| Repeated model hash | 2.984 | 2.954 | 3.182 | 249328651 |
| Decimal-prefix integer convar | 8.070 | 10.527 | 8.640 | 600000 |
| Own-resource state | 2.845 | 4.095 | 3.049 | 25000 |
| Mixed Lua arithmetic | 2.053 | 1.278 | 2.211 | 1420646235 |
| Eight mixed natives by name | 0.987 | 1.094 | 1.002 | 735157013 |
| Eight mixed natives by hash with markers | 0.766 | 0.772 | 0.773 | 735157513 |
| Resource registry, paths and metadata | 24.523 | 33.072 | 25.352 | 155000 |
| Typed KVP reads | 4.217 | 12.199 | 4.439 | 165000 |
| KVP no-sync write, read and delete | 59.024 | 17.381 | 63.015 | 2001000 |
| Repeated KVP prefix scans | 2.537 | 3.080 | 2.824 | 1493693568 |
| Binary resource file reads | 135.743 | 178.376 | 140.023 | 22000 |
| Bcrypt verification | 268.208 | 298.053 | 301.543 | 3 |

All 13 updated Rust medians were higher than the baseline in the full
suite, including named natives and arithmetic. The eight-native hash
loop uses explicit markers throughout. Its 0.001 ms gap to stock is
small relative to console and scheduling variation. KVP mutation still
took 3.63 times as long as stock.

Each completed build comparison issued 57,344 measured HTTP requests.
Each cell below summarizes 14 trials across the two launch orders. The
latencies are medians of the per-trial percentiles. An initial baseline
attempt timed out opening a new TCP connection and was rerun in full.

| Connection mode / workers | Previous Rust req/s | FXServer req/s | Updated Rust req/s | FXServer p50 / p95 (ms) | Updated Rust p50 / p95 (ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Keep-alive / 1 | 6,544 | 403 | 4,882 | 0.368 / 17.415 | 0.068 / 0.250 |
| Keep-alive / 8 | 14,038 | 9,439 | 14,188 | 0.561 / 1.728 | 0.420 / 1.019 |
| Keep-alive / 32 | 12,169 | 10,751 | 13,485 | 2.148 / 6.560 | 1.708 / 4.942 |
| New TCP / 1 | 75 | 76 | 73 | 14.889 / 25.500 | 14.894 / 25.681 |
| New TCP / 8 | 4,802 | 3,992 | 5,296 | 1.118 / 2.083 | 1.102 / 1.783 |
| New TCP / 32 | 4,583 | 6,054 | 6,874 | 4.416 / 7.418 | 4.251 / 7.209 |

The [README commands](../README.md#performance-benchmark) reproduce the
full suite and the isolated dispatch comparison.

## Performance investigation after the KVP changes

Three independent reviews examined KVP mutations, Lua execution and
native dispatch at runtime revision `f47a549`. Two focused probes ran the
release executable and Windows FXServer 38781 on the benchmark host.
Each median pools 18 startup Lua batches per engine, nine in each launch
order after warm-up. The timings use the existing console-marker runner.

| Workload, 2,000 calls per batch | FXServer (ms) | Rust (ms) |
| --- | ---: | ---: |
| Insert distinct integer keys with `SetResourceKvpIntNoSync` | 5.553 | 39.000 |
| Delete prepopulated keys with `DeleteResourceKvpNoSync` | 6.015 | 28.507 |
| Read distinct absent integer keys | 0.856 | 1.575 |
| Invoke `GetConvarInt` by hash with implicit result | 0.725 | 3.164 |
| Invoke the same hash with `ResultAsInteger()` | 0.716 | 0.421 |

For the storage probes, precompute 2,000 distinct key names. Seed the
deletion keys before timing, and open the database before timing absent
reads. Check every inserted value and deleted key after its batch. These
measurements isolate the operations using different key cardinalities from
the 32-key mutation benchmark below. For the dispatch pair, call
`0x935C0AB2` with the same decimal-prefix convar and zero default, caching
the explicit result marker outside the loop. Both versions returned the
expected checksum of 48,000 in every measured batch. This particular
convar returns a nonzero integer on both runtimes.

1. **KVP storage.** A SQLite-only pilot with 4 KiB pages measured
   71.93 ms with a 1,000-frame WAL autocheckpoint
   versus 59.17 ms with 2,000 frames, including a final full checkpoint.
   This roughly doubles the WAL budget and can defer persistence for
   no-sync writes. Test the tradeoff through the actual server, including
   flush latency and crash recovery. In a separate experiment, reducing
   page size to 1 KiB sped up the short-value mutation loop, but updating
   2,048 retained 32 KiB values took 2,599 ms versus 1,098 ms with 4 KiB
   pages. These results favor testing checkpoint frequency first.
   [SQLite WAL behavior](https://www.sqlite.org/wal.html#performance_considerations)
2. **Implicit native results.** The unmarked call falls through to the
   Lua dispatcher, which builds two argument tables. Prototype a direct
   route for exact-arity integer results and compare it with the marked
   control. Check zero, negative integers, result counts, argument errors
   and metamethod side effects against stock before broadening coverage.
   [Dispatcher](../src/scripting/natives/invoke.lua)
3. **Lua instruction accounting.** Profile the vendored interpreter's
   per-opcode count-hook path during the arithmetic workload. The Rust
   callback fires every 1,000 instructions, while Lua checks the counter
   at every traced instruction. Its contribution to the observed gap is
   unmeasured. Verify exhaustion at the same instruction boundary across
   multiple scripts sharing a VM. [Startup VM](../src/scripting/mod.rs)

Two lower-priority experiments are caching integer parsing alongside
each shared convar value and comparing C compiler dispatch strategies for
the vendored Lua interpreter. The former needs cross-VM overwrite tests
and unchanged default coercion. The latter needs an isolated Lua-only
build comparison with matching floating-point and instruction-budget
settings. Neither has a measured server speedup.

## KVP mutation and prefix scans

The expanded Windows benchmark keeps the original 11 workloads and adds
two KVP cases. A mutation batch performs 2,000 iterations. Each iteration
writes an integer without synchronization, reads it, deletes it without
synchronization, and verifies that the deleted key reads as zero. A scan
batch enumerates a 32-key prefix 300 times. It verifies the key count and
includes the order of keys in the checksum.

Both Rust builds used `cargo build --release --locked` and ran against
FXServer 38781 on the same host. Each paired campaign ran once with stock
starting first and once with Rust starting first. The Rust change reuses
prepared SQLite statements for writes, deletes, and prefix queries.
The connection changes synchronization mode only when required.
Synchronous writes, explicit flushes, and normal shutdown use the full
synchronization setting. [SQLite WAL behavior](https://sqlite.org/wal.html#performance_considerations)

The iterator creates the Lua string from the saved key bytes directly.
The most recent small prefix snapshot can be reused by multiple find
handles. Successful writes under that prefix invalidate it for new
handles. Already-open handles retain their original view. The mutation
case measures the no-sync API, and the scan case measures repeated scans
of an unchanged prefix.

The baseline was `69d9bdf` and the updated runtime was `f47a549`.
All 13 workload checksums matched across both runtimes, both builds, and
both launch orders. Lua results pool 18 measured batches per build.

| Lua workload | Previous Rust (ms) | Current FXServer (ms) | Current Rust (ms) |
| --- | ---: | ---: | ---: |
| Integer arithmetic and modulo | 0.297 | 0.189 | 0.323 |
| Repeated `GetHashKey()` | 2.966 | 2.932 | 2.983 |
| Decimal-prefix `GetConvarInt()` | 8.224 | 10.573 | 8.537 |
| Own-resource `GetResourceState()` | 2.840 | 4.080 | 2.929 |
| Lua square roots, powers and bit operations | 2.096 | 1.393 | 2.034 |
| Eight mixed natives by name | 0.930 | 1.164 | 0.957 |
| Eight mixed natives via `Citizen.InvokeNative` | 0.705 | 0.815 | 0.756 |
| Resource registry, paths and metadata | 25.705 | 29.156 | 25.256 |
| Typed KVP reads | 4.200 | 9.315 | 4.360 |
| KVP no-sync write, read and delete | 78.131 | 15.993 | 62.109 |
| Repeated KVP prefix scans | 7.094 | 3.102 | 2.627 |
| Binary resource file reads | 144.432 | 178.731 | 139.225 |
| Bcrypt password verification | 310.931 | 291.733 | 312.094 |

The Rust scan median fell 63%, giving a 1.18× lead over stock in the
pooled results. Rust also led in both launch orders. The mutation median
fell 21%. Stock is still 3.88× faster on that workload. Repeated typed KVP
reads and mixed hash dispatch remained faster than stock in this run,
with slightly higher Rust medians than the baseline campaigns. The
dispatcher and typed KVP decoding algorithms are unchanged.

Both runtimes matched all 99 live startup observations, including seven
new checks covering the original and refreshed search views during writes
and deletes. Rust passed 46 tests in debug and release.

The final run issued 57,344 measured loopback requests. Latencies are
medians of per-trial percentiles. The HTTP implementation was unchanged.

| Connection mode | Workers | FXServer req/s | Rust req/s | FXServer p50 / p95 (ms) | Rust p50 / p95 (ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Keep-alive requested | 1 | 482 | 5,674 | 0.332 / 15.860 | 0.063 / 0.244 |
| Keep-alive requested | 8 | 6,244 | 12,741 | 0.628 / 2.001 | 0.463 / 1.243 |
| Keep-alive requested | 32 | 10,720 | 13,686 | 2.112 / 6.646 | 1.772 / 4.801 |
| New TCP per request | 1 | 80 | 73 | 14.556 / 24.797 | 15.102 / 25.426 |
| New TCP per request | 8 | 4,589 | 3,624 | 1.194 / 2.070 | 1.107 / 1.906 |
| New TCP per request | 32 | 5,091 | 5,594 | 5.304 / 9.041 | 4.978 / 8.182 |

### Release compiler profile experiment

A separate Lua-only run on the baseline source compared Cargo's default
release profile with ThinLTO and one codegen unit, using both launch
orders. All original workload checksums matched. The resulting executable
was 4,274,688 bytes versus 4,393,472 bytes for the baseline.

| Lua workload | Default (ms) | ThinLTO (ms) |
| --- | ---: | ---: |
| Mixed explicit-result hash dispatch | 0.763 | 0.734 |
| Decimal-prefix convar reads | 8.031 | 8.332 |
| Mixed Lua arithmetic | 2.043 | 2.225 |
| Repeated typed KVP reads | 4.201 | 4.256 |

The default release profile is retained because the small hash-dispatch
gain came with higher times in the other workloads.

## Direct hash dispatch and cached KVP reads

Windows Rust release revision `e0ae053` ran the same benchmark against
FXServer 38781 on the same host in both launch orders. All 11 workload
checksums matched the prior run and both engines. Each Lua median pools
18 measured batches per engine.

| Lua workload | Previous Rust (ms) | Stock (ms) | Current Rust (ms) |
| --- | ---: | ---: | ---: |
| Integer arithmetic and modulo | 0.296 | 0.242 | 0.283 |
| Repeated `GetHashKey()` | 2.585 | 2.962 | 2.969 |
| Decimal-prefix `GetConvarInt()` | 7.966 | 10.684 | 8.107 |
| Own-resource `GetResourceState()` | 2.681 | 4.017 | 2.836 |
| Lua square roots, powers and bit operations | 2.007 | 1.382 | 2.020 |
| Eight mixed natives by name | 1.019 | 1.117 | 0.964 |
| Eight mixed natives via `Citizen.InvokeNative` | 1.963 | 0.772 | 0.744 |
| Resource registry, paths and metadata | 25.659 | 28.565 | 25.456 |
| Typed KVP reads | 32.917 | 8.628 | 4.336 |
| Binary resource file reads | 136.486 | 175.337 | 135.311 |
| Bcrypt password verification | 280.016 | 287.353 | 271.529 |

The pooled Rust median was **1.04× faster than stock** for mixed hash
dispatch and **1.99× faster** for repeated typed KVP reads. The hash
speedups were 1.067× and 1.004× in the individual launch orders, a narrow
margin relative to console-marker and scheduling noise. KVP speedups
were 1.95× and 1.99× in the respective orders. The KVP workload measures
repeated reads of three keys following untimed setup. Cold reads, writes,
and prefix scans have different costs.

Both executables matched all **92 startup native observations**, including
the new raw-string metamethod case. Rust's 44 tests passed in each profile.
The KVP regression test verifies cache visibility across Lua VMs,
committed writes and deletes, and reading the database after shutdown.

The same HTTP runner made **57,344 measured requests** to `/dynamic.json`.
Latency values are medians of the per-trial percentiles.

| Connection mode | Workers | FXServer req/s | Rust req/s | FXServer p50 / p95 (ms) | Rust p50 / p95 (ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Keep-alive requested | 1 | 414 | 5,356 | 0.394 / 17.385 | 0.074 / 0.238 |
| Keep-alive requested | 8 | 8,789 | 14,192 | 0.530 / 1.779 | 0.429 / 1.045 |
| Keep-alive requested | 32 | 10,679 | 13,508 | 2.161 / 6.720 | 1.681 / 4.754 |
| New TCP per request | 1 | 74 | 72 | 14.921 / 26.352 | 15.012 / 26.109 |
| New TCP per request | 8 | 4,811 | 5,046 | 1.218 / 1.987 | 1.168 / 1.878 |
| New TCP per request | 32 | 5,452 | 6,096 | 4.884 / 8.201 | 4.580 / 7.650 |

## Hash dispatch and KVP optimization

Rust revision `bdeeac8` was built with `cargo build --release --locked`
and measured against Windows FXServer 38781 on the same host and with
the same runner, workloads, and two launch orders as the baseline below.
Each Lua row pools 18 measured batches per runtime. The checksums
matched the baseline on all 11 workloads.

For common calls with fixed arity and explicit result markers, the hash
dispatcher calls the existing handler directly without packing arguments
into tables. Other calls continue through the general dispatcher, including
calls with unusual argument types or result-marker placement. KVP reads
reuse a prepared SQLite statement and decode the SQLite row's borrowed
bytes before releasing the statement. Reads still query the database.

| Lua workload | Rust baseline (ms) | Rust optimized (ms) | Stock repeat (ms) |
| --- | ---: | ---: | ---: |
| Integer arithmetic and modulo | 0.309 | 0.296 | 0.208 |
| Repeated `GetHashKey()` | 2.661 | 2.585 | 2.949 |
| Decimal-prefix `GetConvarInt()` | 8.399 | 7.966 | 10.398 |
| Own-resource `GetResourceState()` | 2.817 | 2.681 | 3.943 |
| Lua square roots, powers and bit operations | 2.097 | 2.007 | 1.284 |
| Eight mixed natives by name | 1.016 | 1.019 | 1.089 |
| Eight mixed natives via `Citizen.InvokeNative` | 5.159 | 1.963 | 0.771 |
| Resource registry, paths and metadata | 26.222 | 25.659 | 28.543 |
| Typed KVP reads | 48.435 | 32.917 | 8.402 |
| Binary resource file reads | 140.043 | 136.486 | 173.291 |
| Bcrypt password verification | 267.735 | 280.016 | 279.654 |

Rust reduced the hash-dispatch median by 62% and the typed KVP median by
32% versus its baseline. Stock remains 2.55× and 3.92× faster on those
workloads. Stock also remains ahead in the two pure Lua loops. The
bcrypt medians were within 0.2% in the repeat.

The repeat included 57,344 measured HTTP requests. The worker counts
and aggregation match the baseline below. The timing variation across
runs includes changes in the stock measurements. This patch changed
neither HTTP handling nor the Lua interpreter.

| Connection mode | Workers | FXServer req/s | Rust req/s | FXServer p50 / p95 (ms) | Rust p50 / p95 (ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Keep-alive requested | 1 | 412 | 7,854 | 0.362 / 17.842 | 0.065 / 0.194 |
| Keep-alive requested | 8 | 7,698 | 13,747 | 0.556 / 1.790 | 0.454 / 1.030 |
| Keep-alive requested | 32 | 10,753 | 13,688 | 2.157 / 6.448 | 1.658 / 4.918 |
| New TCP per request | 1 | 76 | 72 | 14.576 / 26.147 | 14.988 / 25.971 |
| New TCP per request | 8 | 3,412 | 4,210 | 1.209 / 2.065 | 1.174 / 2.007 |
| New TCP per request | 32 | 5,700 | 6,421 | 4.786 / 8.091 | 4.482 / 7.624 |

The optimized Rust release matched the 91 recorded startup native
observations from FXServer 38781. The debug and release suites each
passed 43 tests.

## Mixed startup workloads, November 30, 2026

The reference was official Windows FXServer build **38781**. The Rust
runtime source was at `cb63468` and built with `cargo build --release --locked`.
The host was an Intel Core i7-13700H (14 cores, 20 logical processors)
running Windows 11 Pro build 26300, with Rust 1.100.1 and Python 3.12.10.
The two runs reversed the server launch order.

The [runner](../tools/server_benchmark.py) installed the same temporary
Lua resources on both servers. Each workload ran one warm-up batch and nine
measured batches per launch order, for 18 measured batches per runtime.
Each batch had its own resource and VM. The runner measured wall-clock
time between Lua console markers, including console delivery and scheduling
noise. Rust ran with its normal VM instruction budget. KVP seeding and
writing the binary payload happened before the timing marker.

The timed batches made **4,680,108 native calls** across 19 distinct
natives and ran **1,800,000** additional Lua-only iterations. The
repeated-name, convar and own-state rows each call one native per
iteration. The mixed rows call the same eight natives per iteration,
covering model hashes, typed convars and resource identity. Their checksums
differ by one per iteration because the hash workload's resource name is
one character longer. The registry row makes six calls per iteration,
the KVP row three, and the binary file row two (one named and one by hash).
The bcrypt row uses the same fixed cost-11 digest and synthetic password
on both servers. All workload checksums matched between runtimes and
launch orders.

| Workload | Iterations per batch | FXServer median (ms) | Rust median (ms) | FXServer time / Rust time | Checksum |
| --- | ---: | ---: | ---: | ---: | ---: |
| Integer arithmetic and modulo | 25,000 | 0.229 | 0.309 | 0.74 | 1097952912 |
| Repeated `GetHashKey()` | 25,000 | 2.876 | 2.661 | 1.08 | 249328651 |
| Decimal-prefix `GetConvarInt()` | 25,000 | 10.254 | 8.399 | 1.22 | 600000 |
| Own-resource `GetResourceState()` | 25,000 | 3.928 | 2.817 | 1.39 | 25000 |
| Lua square roots, powers and bit operations | 25,000 | 1.289 | 2.097 | 0.61 | 1420646235 |
| Eight mixed natives by name | 500 | 1.171 | 1.016 | 1.15 | 735157013 |
| Eight mixed natives via `Citizen.InvokeNative` | 500 | 0.819 | 5.159 | 0.16 | 735157513 |
| Resource registry, paths and metadata | 5,000 | 27.103 | 26.222 | 1.03 | 155000 |
| Typed KVP reads | 5,000 | 8.625 | 48.435 | 0.18 | 165000 |
| Binary resource file reads | 1,000 | 164.226 | 140.043 | 1.17 | 22000 |
| Bcrypt password verification | 3 | 251.915 | 267.735 | 0.94 | 3 |

FXServer took about one-sixth of Rust's time on the mixed hash-dispatch
workload and one-fifth on the KVP reads. The direction of both differences
was consistent across launch orders. The registry medians were within 7%
of each other in each launch order.

### Loopback HTTP

The client made **57,344 measured requests** to `/dynamic.json`, excluding
warm-up. Each row pools 14 trials per runtime, with the request order
alternating. Throughput is the trial median. The p50 and p95 columns show
the median of the respective per-trial latency values. Both runtimes
returned HTTP 200 with matching checked status fields. Response sizes were
126–127 bytes for FXServer and 125 bytes for Rust.

| Connection mode | Workers | FXServer req/s | Rust req/s | FXServer p50 / p95 (ms) | Rust p50 / p95 (ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Keep-alive requested | 1 | 452 | 5,857 | 0.226 / 14.510 | 0.067 / 0.206 |
| Keep-alive requested | 8 | 11,582 | 15,223 | 0.505 / 1.509 | 0.410 / 0.848 |
| Keep-alive requested | 32 | 11,591 | 14,334 | 2.013 / 6.146 | 1.601 / 4.661 |
| New TCP per request | 1 | 89 | 84 | 15.157 / 16.196 | 15.204 / 16.309 |
| New TCP per request | 8 | 3,959 | 4,500 | 1.275 / 2.109 | 1.182 / 1.892 |
| New TCP per request | 32 | 5,280 | 5,207 | 5.513 / 9.707 | 5.397 / 9.477 |

These are synthetic startup-script and loopback HTTP measurements. They
cover startup Lua, the native bridge and local storage paths. The test
does not exercise connected FiveM clients, OneSync, or the live gameplay
tick. Use the [Windows benchmark commands](#reproduce-on-windows) to run
the current suite in both launch orders.

## Historical optimization results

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

## Repeat benchmark on the same Windows host

The unchanged benchmark runner compared two Rust releases and official
FXServer Windows build 38781 on an AMD Ryzen 5 5500 (6 cores, 12 threads)
running Windows 11 Pro build 26300. The Rust baseline was `380ff48` and the
later build was `ee136a2`. Both used rustc 1.100.1 and
`cargo build --release --locked`. The loopback client used Python 3.12.14.
Each Rust build ran twice with the stock server, once in each launch order.
The four campaigns completed 114,688 measured HTTP requests. The checked
status fields matched, and response sizes were 109 bytes for the baseline,
127 bytes for the later build, and 126–127 bytes for stock.

Each cell shows median requests per second, then the medians of the
per-trial p50 and p95 latencies in milliseconds. Each Rust cell covers 14
trials and each stock cell covers 28.

| Connection mode | Workers | FXServer req/s · p50 / p95 | Rust `380ff48` req/s · p50 / p95 | Rust `ee136a2` req/s · p50 / p95 |
| --- | ---: | ---: | ---: | ---: |
| Keep-alive requested | 1 | 2,953 · 0.167 / 0.481 | 7,386 · 0.108 / 0.157 | 7,723 · 0.117 / 0.165 |
| Keep-alive requested | 8 | 7,565 · 0.934 / 1.891 | 9,066 · 0.777 / 1.502 | 8,738 · 0.831 / 1.545 |
| Keep-alive requested | 32 | 7,265 · 3.738 / 8.106 | 8,487 · 3.187 / 6.887 | 8,141 · 3.275 / 7.254 |
| New TCP per request | 1 | 1,369 · 0.414 / 0.582 | 2,205 · 0.374 / 0.479 | 2,075 · 0.364 / 0.468 |
| New TCP per request | 8 | 4,973 · 1.544 / 2.143 | 5,233 · 1.472 / 2.040 | 5,031 · 1.507 / 2.147 |
| New TCP per request | 32 | 4,869 · 6.070 / 9.390 | 5,081 · 5.871 / 9.099 | 5,136 · 5.840 / 8.949 |

The later Rust build served 3.6% fewer requests per second with 8 keep-alive
workers and 4.1% fewer with 32. Both launch orders showed those decreases.
At 32 workers with a new TCP connection per request, the pooled throughput
was 1.1% higher and the direction reversed between launch orders. The stock
server closed 32, 48, and 64 connections in the median keep-alive trials at
1, 8, and 32 workers respectively. Both Rust builds kept those connections
open until the client closed them. The end-to-end measurements include
different payloads and connection behavior. Server CPU cost and the cause
of the earlier Intel-host result remain open.

Each Lua batch contains 25,000 operations. The table reports median
milliseconds from 18 batches per Rust build and 36 stock batches per
workload. Checksums matched in every campaign.

| Lua workload | FXServer (ms) | Rust `380ff48` (ms) | Rust `ee136a2` (ms) | Checksum |
| --- | ---: | ---: | ---: | ---: |
| Integer arithmetic and modulo | 0.455 | 0.490 | 0.561 | 1097952912 |
| `GetHashKey()` | 4.778 | 3.747 | 3.825 | 249328651 |
| `GetConvarInt()` | 16.230 | 10.476 | 12.724 | 600000 |
| `GetResourceState()` | 6.005 | 3.849 | 4.218 | 25000 |

To repeat this comparison, build the two commits in separate worktrees with
separate Cargo target directories. Use the unchanged runner and the
[Windows reproduction commands](#reproduce-on-windows), substituting each executable in
turn and keeping the results from both launch orders.

## Remaining 1.5× benchmark targets on Windows

On December 7, 2026, the unchanged `tools/server_benchmark.py` compared
Windows FXServer 38781 with Rust `480c878` built with rustc 1.100.1 and
`cargo build --release --locked`. The client used Python 3.12.10 on Windows
11 Pro build 26300 and an Intel Core i7-13700H (14 cores, 20 logical
processors). The stock executable SHA-256 was
`6fef8c145dfc190dbd5e7ec1d6c87921d45763afec8830276b69f98ea2ab0172`.
There were nine measured Lua batches and seven measured HTTP trials per
server and condition in each launch order.

| Launch order | Workload | FXServer median | Rust median | Rust speed ratio |
| --- | --- | ---: | ---: | ---: |
| Stock first | Three cost-11 bcrypt verifications | 425.529 ms | 404.331 ms | 1.05× |
| Rust first | Three cost-11 bcrypt verifications | 373.968 ms | 397.218 ms | 0.94× |
| Stock first | Fresh TCP, 1 worker | 205.8 req/s | 179.6 req/s | 0.87× |
| Rust first | Fresh TCP, 1 worker | 220.4 req/s | 212.8 req/s | 0.97× |
| Stock first | Fresh TCP, 32 workers | 2,564.0 req/s | 2,452.1 req/s | 0.96× |
| Rust first | Fresh TCP, 32 workers | 2,204.7 req/s | 2,212.2 req/s | 1.00× |

Lua speed ratios divide stock time by Rust time. HTTP speed ratios divide
Rust throughput by stock throughput. The bcrypt timing includes three
synchronous verifications per batch with checksum 3 in every measured batch.
All 13 Lua workload checksums matched across servers and orders. For
example, named native batches took 3.780/1.944 ms (FXServer/Rust) stock first
and 2.933/1.788 ms Rust first, with checksum 735157013. The resource
registry batch was slower on Rust in both orders (94.118 vs. 75.437 ms
and 91.233 vs. 64.013 ms).

| Launch order | Fresh TCP workers | FXServer p50 / p95 | Rust p50 / p95 |
| --- | ---: | ---: | ---: |
| Stock first | 1 | 1.255 / 18.473 ms | 1.038 / 16.060 ms |
| Rust first | 1 | 1.310 / 20.322 ms | 1.053 / 16.951 ms |
| Stock first | 32 | 11.367 / 19.276 ms | 11.639 / 19.925 ms |
| Rust first | 32 | 13.052 / 22.445 ms | 12.695 / 21.661 ms |

Across both launch orders the runner completed 57,344 measured HTTP
requests over all worker counts and both connection policies. Each server
closed 192 connections per one-worker fresh-TCP trial and 512 per
32-worker trial. The checked status fields matched. The response used 126
bytes on Rust and 126–127 bytes on stock.

The 1.5× target on these runs would require at most 283.686/249.312 ms
per bcrypt batch, at least 308.7/330.7 req/s for one fresh TCP worker,
and at least 3,846.0/3,307.1 req/s for 32 fresh TCP workers
(stock-first/Rust-first). The measured release missed all three thresholds.
Use the [README benchmark commands](../README.md#performance-benchmark)
to reproduce both launch orders.

### Paired TCP connect timing

A separate run timed successful calls to Python's
`socket.create_connection` with `perf_counter_ns` around the original
function. It reused the benchmark's Python HTTP client, request, timeout
and connection-close policy. It ran only the 1- and 32-worker fresh TCP
conditions after the registry state workload had finished. It used the
usual warmup and seven measured trials for each server in each launch order,
alternating which server was measured first. The instrumented timing is
separate from the acceptance results.

| Launch order | Workers | FXServer connect p95 | Rust connect p95 | FXServer connects >10 ms | Rust connects >10 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| Stock first | 1 | 15.388 ms | 15.232 ms | 380 / 1,344 | 342 / 1,344 |
| Rust first | 1 | 20.944 ms | 15.003 ms | 446 / 1,344 | 444 / 1,344 |
| Stock first | 32 | 10.849 ms | 11.043 ms | 304 / 3,584 | 252 / 3,584 |
| Rust first | 32 | 11.703 ms | 11.523 ms | 432 / 3,584 | 368 / 3,584 |

At one worker the median per-trial share of elapsed time inside
`socket.create_connection` was 86.9%/86.8% for stock and 88.1%/88.2% for
Rust (stock-first/Rust-first). That leaves a conditional speedup of about
1.14× over the measured Rust trial if connect durations stay fixed and the
rest of the work takes zero time. At 32 workers the connect calls overlap.
Their summed durations cannot establish the fraction of wall time spent
in connection setup.

Windows Performance Recorder denied the Network profile with
`0xc5585011`. The user-space timing includes socket creation, address
resolution and the connect call. It does not attribute time to client
scheduling, Winsock, server accept or task wakeup. Paired kernel traces
remain necessary before proposing a listener change on this evidence.

## HTTP write coalescing and live status caching

The Windows host and Python client were the same as in the
[December 7 benchmark](#remaining-15-benchmark-targets-on-windows).
The Rust baseline executable was `480c878`. Each focused A/B run reused
the standard HTTP trial definitions and alternated trial order. It included
nine measured batches each for the resource-state and cost-11 password
workloads, and seven HTTP trials per worker count, connection policy,
executable and launch order. Password and resource-state checksums
matched at 3 and 25,000 respectively.

### Contiguous writes on Windows

The prototype delivered the same HTTP response through an Axum listener
whose stream exposed scalar writes to Hyper. This made Hyper combine the
headers and chunked response bytes in its contiguous write buffer. HTTP
and TCP connection policies stayed the same.

| Workload | Baseline first, req/s before → after | Prototype first, req/s before → after |
| --- | ---: | ---: |
| Fresh TCP, 1 worker | 199.6 → 228.7 (+14.6%) | 174.8 → 218.5 (+25.1%) |
| Fresh TCP, 32 workers | 2,725.4 → 2,731.0 (+0.2%) | 2,602.7 → 2,587.9 (−0.6%) |
| Keep-alive, 32 workers | 4,639.2 → 4,468.1 (−3.7%) | 4,661.6 → 4,285.2 (−8.1%) |

At one fresh-TCP worker, the p95 stayed around 16 ms. At 32 keep-alive
workers, the p95 rose from 14.089 to 14.486 ms with the baseline first
and from 13.856 to 14.815 ms with the prototype first. The server retains
Hyper's usual vectored writes because the one-worker throughput gains
came with a repeatable concurrent keep-alive regression.

### Cached dynamic status

`/dynamic.json` already had a serialized startup snapshot. With local game
sessions enabled it still cloned and serialized the JSON for every request,
including an empty server. Requests now reuse the startup bytes at zero
clients and cache the last rendered nonzero player count. Each response
reads the current connected count. A published status revision creates
a fresh snapshot and its own cache.

An isolated release test timed the original clone-and-serialize path and
the cache through the same status snapshot and session registry. It used
zero, one and two sessions populated through the in-process registry.
For each count it warmed both paths, checked that the JSON bytes matched,
and alternated the order of seven batches of 100,000 calls. The table shows
median nanoseconds per call including the roster count lookup and bytes
retrieval. It excludes HTTP framing, sockets and client processing.

| Connected sessions | Previous response preparation | Cached response preparation |
| --- | ---: | ---: |
| 0 | 1,359.50 ns | 78.32 ns |
| 1 | 1,654.75 ns | 82.81 ns |
| 2 | 1,545.87 ns | 86.11 ns |

With `local_game = true` and zero connected clients, the HTTP A/B gave
mixed throughput results. The table shows medians of seven trials per
build and launch order using the existing request and worker counts.

| Workload | Baseline first, req/s before → after | Cache first, req/s before → after |
| --- | ---: | ---: |
| Keep-alive, 1 worker | 4,406.7 → 4,285.8 | 3,650.6 → 4,026.2 |
| Keep-alive, 32 workers | 4,862.4 → 4,758.5 | 4,369.1 → 4,332.1 |
| Fresh TCP, 1 worker | 224.7 → 218.7 | 167.3 → 173.3 |
| Fresh TCP, 32 workers | 2,606.8 → 2,700.7 | 2,616.3 → 2,526.6 |

At 32 workers, keep-alive p95 rose from 13.342 to 13.739 ms and from
14.491 to 15.253 ms across the two orders. Fresh TCP p95 was
18.095 → 18.215 ms and 18.478 → 18.405 ms. The password workload served
as a control because this change did not touch it. It measured
378.026 → 369.194 ms and 398.847 → 367.797 ms, showing run-to-run
variation even for an unchanged implementation.

### Unchanged FXServer comparison after caching

The standard runner uses the default Rust configuration with local game
sessions disabled, so it does not exercise the cache. It completed another
57,344 measured HTTP requests and matched all 13 Lua checksums against both
the baseline run and stock in each launch order.

| Launch order | Workload | FXServer median | Rust median | Rust speed ratio |
| --- | --- | ---: | ---: | ---: |
| Stock first | Three cost-11 bcrypt verifications | 371.191 ms | 391.385 ms | 0.95× |
| Rust first | Three cost-11 bcrypt verifications | 370.683 ms | 385.736 ms | 0.96× |
| Stock first | Fresh TCP, 1 worker | 161.5 req/s | 189.4 req/s | 1.17× |
| Rust first | Fresh TCP, 1 worker | 172.3 req/s | 140.2 req/s | 0.81× |
| Stock first | Fresh TCP, 32 workers | 2,955.3 req/s | 3,353.3 req/s | 1.13× |
| Rust first | Fresh TCP, 32 workers | 3,053.4 req/s | 3,074.4 req/s | 1.01× |

| Launch order | Fresh TCP workers | FXServer p50 / p95 | Rust p50 / p95 |
| --- | ---: | ---: | ---: |
| Stock first | 1 | 1.176 / 17.740 ms | 0.874 / 16.934 ms |
| Rust first | 1 | 1.201 / 16.294 ms | 1.029 / 16.147 ms |
| Stock first | 32 | 9.450 / 15.856 ms | 8.796 / 14.639 ms |
| Rust first | 32 | 9.734 / 16.866 ms | 9.448 / 15.855 ms |

Compared with the baseline, the one-worker Rust throughput increased in
the stock-first run (179.6 to 189.4 req/s) and decreased in the Rust-first
run (212.8 to 140.2 req/s). Stock also changed between campaigns. The
32-worker throughput increased for both executables in both orders.
These runs leave all three 1.5× targets open. Repeat them with the
[standard benchmark commands](../README.md#performance-benchmark).

## Synchronous bcrypt retest on AMD Zen 3

The December 8, 2026 Windows retest used an AMD Ryzen 5 5500, stock
FXServer 38781, and the unchanged Rust release from `7c91195`. The
standard runner used nine measured batches per runtime in each launch
order. Each password batch made three synchronous cost-11 calls and
returned checksum 3. All 13 Lua workload checksums matched the stock
runtime in both runs.

| Launch order | FXServer bcrypt | Rust bcrypt | Stock / Rust | Rust budget for 1.5× |
| --- | ---: | ---: | ---: | ---: |
| Stock first | 351.984 ms | 315.454 ms | 1.12× | 234.656 ms |
| Rust first | 329.245 ms | 319.078 ms | 1.03× | 219.497 ms |

The same runs measured the following median fresh TCP throughput and
p50/p95 latencies.

| Launch order | Workers | FXServer req/s | Rust req/s | FXServer p50/p95 | Rust p50/p95 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Stock first | 1 | 209.9 | 217.1 | 0.802/16.021 ms | 0.672/15.866 ms |
| Rust first | 1 | 342.9 | 366.1 | 0.615/15.454 ms | 0.503/15.419 ms |
| Stock first | 32 | 3,007.2 | 3,235.7 | 9.122/17.645 ms | 8.707/14.262 ms |
| Rust first | 32 | 3,700.5 | 3,842.8 | 7.927/13.120 ms | 7.593/12.436 ms |

A standalone release pilot unrolled all 16 Blowfish rounds and moved each
round-key XOR onto the independent half before combining the round
function's result. It kept the full bcrypt expansion. The candidate
matched all 90 differential cases per run across five cost values, three
salts and six synthetic inputs, including binary and 72-byte inputs.
Ten alternating trials of three cost-11 calls gave these medians.

| Compilation and CPU affinity | Reference kernel | Candidate kernel |
| --- | ---: | ---: |
| Default x86-64, unpinned | 308.206 ms | 288.607 ms |
| Zen 3 target, logical CPU 2 | 295.487 ms | 271.209 ms |
| Zen 3 target, logical CPU 6 | 288.556 ms | 265.531 ms |

The standalone pilot excludes the Lua native and uses different vectors
from the server benchmark. Its fastest median still exceeds both
server-side budgets. The candidate was kept out of the production
verifier and the 1.5× roadmap item remains open. Use the
[standard benchmark commands](../README.md#performance-benchmark) to
repeat the server baseline.

## Bcrypt x86-64 round experiment

A follow-up Windows run on the same Ryzen 5 5500 compared the original
release verifier and a separate Rust release that replaced the Blowfish
encryption round with an unrolled x86-64 BMI2 implementation. The candidate
extracted S-box indices through byte registers, scheduled the four lookups
and moved the round-key XOR ahead of the dependent chain. The bcrypt
password and salt expansion counts were unchanged. The Lua wrapper and
constant-time digest comparison were shared with the original build.

A second instruction schedule was also measured in isolation. Both
schedules matched 90 complete digests across five costs, three salts and
six synthetic inputs, including binary and 72-byte inputs. In ten
alternating three-call trials pinned to logical CPU 6, the two schedules
took 263.076 and 264.165 ms at cost 11. Their paired RustCrypto reference
medians were 288.827 and 287.093 ms. The faster schedule headed the
end-to-end comparison and passed all three password native tests in
release mode.

The unchanged server benchmark ran the baseline and candidate in both
launch orders. It used nine measured batches of three synchronous cost-11
verifications per runtime per run. All 13 Lua checksums matched across
all four runs, including the bcrypt checksum of 3.

| Rust build | Launch order | FXServer bcrypt | Rust bcrypt | Stock / Rust |
| --- | --- | ---: | ---: | ---: |
| Baseline | Stock first | 339.353 ms | 308.012 ms | 1.10× |
| BMI2 candidate | Stock first | 334.852 ms | 264.154 ms | 1.27× |
| BMI2 candidate | Rust first | 330.786 ms | 265.614 ms | 1.25× |
| Baseline | Rust first | 340.074 ms | 306.075 ms | 1.11× |

Candidate fresh TCP medians from the same standard runs follow.

| Launch order | Workers | FXServer req/s | Rust req/s | FXServer p50/p95 | Rust p50/p95 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Stock first | 1 | 266.9 | 319.3 | 0.630/15.787 ms | 0.464/15.536 ms |
| Rust first | 1 | 314.0 | 269.2 | 0.587/15.869 ms | 0.498/15.701 ms |
| Stock first | 32 | 3,427.0 | 3,705.9 | 8.370/14.266 ms | 7.810/13.759 ms |
| Rust first | 32 | 3,802.8 | 3,935.5 | 7.682/12.906 ms | 7.443/12.509 ms |

The 1.5× gate would have required 223.235 ms in the stock-first candidate
run and 220.524 ms in the Rust-first candidate run. The production verifier
continues to use RustCrypto. The [standard runner](../tools/server_benchmark.py)
was used with the same options for the baseline and candidate and
`--reverse-order` for the reversed measurements.

## Bcrypt key words and S-box layout

The next Windows experiment on the same Ryzen 5 5500 reused the BMI2
round from the preceding experiment. It formed the 18 cyclic 32-bit
words for the password and the salt once per verification, then reused
those words for all 4,096 alternating key expansions at cost 11. The
initial salted expansion and all Blowfish encryptions still ran. The
candidate cleared its temporary key arrays after use. The Lua API, hash
format, and digest comparison followed the existing verifier.

Four 64-byte-aligned S-box layouts used strides of 256, 257, 272, and
320 words between table starts. Each layout was rebuilt and verified as
a distinct executable. All 90 complete digests matched per layout,
including binary and 72-byte inputs. Ten alternating three-call trials
on logical CPU 6 measured these cost-11 kernel medians.

| S-box stride | RustCrypto reference | Key-word candidate |
| ---: | ---: | ---: |
| 256 words | 296.819 ms | 267.412 ms |
| 257 words | 292.083 ms | 266.472 ms |
| 272 words | 293.403 ms | 267.966 ms |
| 320 words | 291.498 ms | 268.303 ms |

The 257-word candidate passed all three release password native tests
and advanced to the standard server benchmark. The table compares it
with a same-session repeat of the preceding BMI2-only build. Each row
uses nine batches of three synchronous cost-11 verifications per
runtime. All 13 Lua checksums matched across all four runs.

| Rust build | Launch order | FXServer 38781 | Rust | Stock / Rust |
| --- | --- | ---: | ---: | ---: |
| BMI2 only | Stock first | 373.630 ms | 287.285 ms | 1.30× |
| Key words and 257-word stride | Stock first | 359.438 ms | 293.156 ms | 1.23× |
| Key words and 257-word stride | Rust first | 360.941 ms | 283.695 ms | 1.27× |
| BMI2 only | Rust first | 363.529 ms | 284.927 ms | 1.28× |

Candidate fresh TCP medians from the same standard runs follow.

| Launch order | Workers | FXServer req/s | Rust req/s | FXServer p50/p95 | Rust p50/p95 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Stock first | 1 | 352.0 | 265.2 | 0.610/16.065 ms | 0.505/15.848 ms |
| Rust first | 1 | 221.3 | 255.0 | 0.676/15.930 ms | 0.489/16.030 ms |
| Stock first | 32 | 3,386.6 | 3,488.0 | 8.192/16.224 ms | 7.758/13.209 ms |
| Rust first | 32 | 3,213.6 | 3,442.7 | 8.158/18.794 ms | 7.995/16.377 ms |

The candidate took 2.0% longer than the BMI2-only build in the
stock-first run and 0.4% less time in the Rust-first run. The stock
medians for the candidate require 239.625 ms and 240.628 ms to meet
the 1.5× gate, respectively. The production verifier remains unchanged.
Follow the [standard benchmark commands](../README.md#performance-benchmark)
and reverse launch order for the paired comparison.

## Local Windows retest of bcrypt and fresh TCP

On December 11, 2026, the standard benchmark ran Windows FXServer 38781
and Rust release `223d385` on the same Windows 11 Pro host (build 26300,
Core i7-13700H). Both servers bound to IPv4 loopback. The reference
executable matched the pinned SHA-256. Build the Rust revision with
`cargo build --release --locked` and use the standard benchmark command,
once per launch order. Within each order the runner alternates which
server receives the first HTTP trial.

| Launch order | Stock bcrypt | Rust bcrypt | Stock / Rust |
| --- | ---: | ---: | ---: |
| Stock first | 251.357 ms | 267.677 ms | 0.939× |
| Rust first | 253.356 ms | 268.030 ms | 0.945× |

Bcrypt times are medians of nine batches per server per launch order.
The original digest uses cost 11 and each batch performs three synchronous
verifications. The checksum was 3 in every measured batch. All 13 Lua
workload checksums matched across both servers and launch orders.

| Launch order | Workers | Stock req/s | Rust req/s | Rust / stock | Stock p50 / p95 | Rust p50 / p95 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Stock first | 1 | 150.286 | 121.061 | 0.806× | 0.635 / 16.024 ms | 13.438 / 16.068 ms |
| Rust first | 1 | 122.142 | 96.472 | 0.790× | 12.758 / 16.121 ms | 14.852 / 16.159 ms |
| Stock first | 32 | 5,971.124 | 5,815.743 | 0.974× | 4.791 / 8.206 ms | 4.515 / 7.612 ms |
| Rust first | 32 | 6,058.799 | 5,708.310 | 0.942× | 4.560 / 7.772 ms | 4.846 / 8.804 ms |

Rates and latency percentiles are medians from seven measured trials of
`GET /dynamic.json` per server, order, and worker count. Each trial issued
192 requests at one worker or 512 at 32 workers. All 19,712 measured
requests in these conditions returned HTTP 200 and closed their connection.
The initial status response had the same five checked field values. Rust
returned 126 bytes in both orders and stock returned 126 and 127.

All three measured workloads remain below the 1.5× requirement. The
one-worker stock median latency varied from 0.635 to 12.758 ms between
launch orders. These measurements establish the current baseline on
this host. Timing traces across acceptance and first response would help
locate the latency variation. Repeat both orders with unchanged workload
settings when comparing a candidate.
