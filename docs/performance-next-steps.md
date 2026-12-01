# Four remaining FXServer performance targets

The reference is Windows FXServer 38781. The last full comparison used
Rust runtime `30d5c33e9` on the same host. Meeting the target requires at
least 1.5× in each launch order on the original workload. The thresholds
below show the work required against those particular stock medians.
Recalculate them from fresh paired runs when evaluating a candidate.

| Workload | Rust, stock first | Goal, stock first | Rust, Rust first | Goal, Rust first |
| --- | ---: | ---: | ---: | ---: |
| Mixed Lua arithmetic | 2.8052 ms | ≤1.9739 ms | 2.2458 ms | ≤1.6026 ms |
| Three cost-11 bcrypt verifications | 395.4016 ms | ≤251.4635 ms | 380.9669 ms | ≤240.3434 ms |
| New TCP connection per request, one worker | 137.45 req/s | ≥195.99 req/s | 122.21 req/s | ≥198.87 req/s |
| New TCP connection per request, 32 workers | 3,107.00 req/s | ≥4,667.29 req/s | 3,069.86 req/s | ≥4,510.31 req/s |

[Original workloads and benchmark results](benchmarks.md#integer-loop-batching-and-connection-experiments)

## Mixed Lua arithmetic

The original workload needs about 29% less time in each launch order
relative to its previous Rust medians. A supplemental standalone MSVC
release diagnostic used the same 25,000-iteration body, rotated variant
order and checked the result of all 60 samples per variant.
The existing VM already specializes squaring and calls to the original
numeric `floor` and `sqrt` functions. This body executes 19 instructions
per iteration, with 18 interpreter dispatches after the existing fusion.

| Diagnostic variant | Median |
| --- | ---: |
| Bundled Lua with the 1,000-instruction count hook | 1.265 ms |
| Count hook disabled | 1.139 ms |
| Lua script with localized math function references | 0.978 ms |
| Equivalent native arithmetic with runtime divisors | 0.183 ms |
| Equivalent native arithmetic with constant divisors | 0.088 ms |

These are diagnostic timings outside the server. All variants returned
1,420,646,235. Disabling the count hook saves only about 10% in this
diagnostic and removes a runtime requirement. Localizing the functions
changes how the script observes reassignment of the math table or its
functions. The native timings show headroom in the arithmetic itself.
Neither diagnostic isolates the cost of the guards a VM optimization
would require.

1. At the existing integer loop batching entry, predecode a bounded
   straight-line block of supported numeric and bitwise Lua operations.
   Derive register and constant operands and the executed instruction
   count from the loaded bytecode. Reject unsupported instructions,
   alternate entries, branches, allocations, calls and other effects in
   the initial prototype.
2. Limit each chunk by the loop's remaining iterations, a fixed cap and
   the number of original instructions that fit before the next count
   hook. Restore the original register values and tags, loop control
   slots, stack top, saved PC and hook count at each handoff. Preserve
   floating-point evaluation order and integer wrapping. Use ordinary
   evaluation for any operation whose types or effects cannot be proven.
3. Add guarded raw table reads and one-argument numeric library calls
   once scalar execution matches. Check the original math function's
   identity and the existing call-frame guards. Cache lookups within a
   chunk only while no hook, allocation or callback can invalidate the
   values. On a type or lookup miss, resume ordinary dispatch with the
   same registers and hook state at the corresponding original PC.
4. Compare with forced scalar execution using different loop bounds,
   register layouts and constants. Cover negative and overflowing
   integers, signed zero, NaN, replaced functions, metamethods, writes by
   hooks, yields and instruction exhaustion. Measure the unchanged
   server benchmark before extending the prototype.

## Bcrypt verification

The cost-11 target requires about a 37% reduction in synchronous verification
time. The bcrypt key schedule runs 4,097 expansions and each expansion performs
521 serial Blowfish encryptions that update the key state. That makes
2,134,537 encryptions before the final 192. Parallel independent hashes can
improve throughput for multiple callers. Each Lua call in this workload
requires its result before the next call begins.
[Original Eksblowfish algorithm](https://usenix.org/legacy/publications/library/proceedings/usenix99/provos/provos_html/node4.html)

First compare hardware counters and elapsed time for the existing verifier
and stock on the same P-core with the same cost, input and digest. Attribute
cycles to key expansion, the dependent S-box loads and the rest of the
native. Repeat with synthetic passwords and salts beyond the benchmark case.
Only pursue an alternative full-cost backend or code generation strategy if
the single-call kernel has measurable headroom. The previous SIMD gathers,
S-box layout changes, scalar scheduling, Openwall and Zig comparisons did
not produce a repeatable gain near the required budget. The existing
verifier remains the baseline.

Use unhalted core and reference cycles, retired instructions and cache
misses alongside wall time to distinguish backend gains from scheduling.
The host exposes these counters, and the two logical cores used in the
prior order-sensitive pilot are both P-cores. At the historical pooled
target of 81.195 ms per call, even a sustained 5 GHz allows only about
11.9 cycles per Blowfish round on average before wrapper overhead. This
is a budget for a proposed implementation. [Intel Core i7-13700H specifications](https://www.intel.com/content/www/us/en/products/sku/232128/intel-core-i713700h-processor-24m-cache-up-to-5-00-ghz/specifications.html)

Any candidate must retain the current accepted hash prefixes, cost limits,
binary and NUL handling, the 72-byte boundary, malformed input behavior and
constant-time digest comparison. Measure individual synchronous
verifications before running the normal three-call Lua batch.

## Fresh TCP connections

A supplemental diagnostic ran the current Rust executable with the original
Python HTTP client, request, timeout and connection-close header. It timed
the explicit connect, request send, response headers and response body
separately. This diagnostic used seven trials per condition without startup
Lua workloads. It did not time stock in the same trials.

| Workers | Median throughput | Connect share of accumulated request time | Connect p95 | Connect calls over 10 ms |
| --- | ---: | ---: | ---: | ---: |
| 1 | 74 req/s | 96.27% | 15.527 ms | 1,195 / 1,344 |
| 32 | 4,537 req/s | 54.59% | 7.064 ms | 53 / 3,584 |

At one worker, if connect time stayed fixed and all subsequent work took
zero time, the per-trial speedup bound would be 1.036× to 1.042× in this
diagnostic. This conditional bound does not establish whether the listener
can affect connect time. At 32 workers the phases overlap across clients,
so accumulated connect share is not a bound on elapsed throughput.

1. Capture paired Windows ETW traces for the same client and both servers.
   Correlate client socket readiness and error checks with SYN, accept,
   request first byte, server task wakeup and response first byte. Capture
   both worker counts since their latency distributions differ.
   The installed Network profile includes TCP/IP and context switches.
   Add the Winsock AFD provider if the initial trace cannot resolve socket
   completion. Match process, thread and port for each event sequence
   and check for dropped events.
   [Windows Performance Recorder](https://learn.microsoft.com/en-us/windows-hardware/test/wpt/introduction-to-wpr) · [CPython 3.12.10 connect path](https://github.com/python/cpython/blob/v3.12.10/Modules/socketmodule.c#L3213-L3284)
2. Prototype a bounded overlapped accept pool only if the trace attributes
   enough delay to server-side accept and wakeup. Mio 1.2.5 currently uses
   the standard Windows listener accept call after readiness. A prototype
   can use preposted `AcceptEx` with zero initial receive length so idle
   connections do not hold accept slots while waiting for HTTP bytes.
   Preserve shutdown, cancellation and ownership of accepted sockets.
   Stock already uses libuv, whose Windows implementation preposts
   overlapped accepts. An implementation needs measured headroom against
   that path. [Microsoft AcceptEx documentation](https://learn.microsoft.com/en-us/windows/win32/api/winsock/nf-winsock-acceptex) · [Stock listener](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/net-tcp-server/src/UvTcpServer.cpp) · [Windows libuv accept implementation](https://github.com/nodejs/node/blob/v22.23.4/deps/uv/src/win/tcp.c#L371-L429)
3. If the delay is in client scheduling or Winsock after socket readiness,
   keep the one-worker target open under the original client. HTTP
   serialization changes cannot recover that part of the interval. Report
   any separate client measurements as diagnostics.

The previous results require recovering about 2.17 to 3.15 ms per request
at one worker and 53 to 55 ms per 512-request trial at 32 workers. These
are derived from reciprocal median trial rates. Compare closure counts and
p50/p95 latency alongside throughput. Validate HTTP framing, partial reads, pipelining, malformed
requests, keep-alive, IPv4 and IPv6, a port of zero, idle accepted
connections, resets and shutdown before considering a listener change.

## Acceptance

Use the [existing benchmark commands](../README.md#performance-benchmark)
with release builds, the same FXServer artifact and both launch orders.
Preserve the workload definitions, bcrypt work factor, Lua instruction
budget and HTTP connection policy. Profiling instruments are diagnostic.
Check workload checksums, Lua return and fallback behavior, HTTP response
semantics, request counts and latency. Report regressions and keep each
target open until both launch orders satisfy its threshold.
