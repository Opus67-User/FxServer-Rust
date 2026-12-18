# TCP and Lua memory on Windows, December 18

The [measurements](observations/2026-12-18/windows-tcp-memory.json) compare `10dbe421` with `a7167147` on Windows 11 Pro 10.0.26300, Ryzen 5 5500, Rust 1.100.1, Python 3.12.14, psutil 7.2.2 and Node 26.15.0. Both release builds include the December 18 resource, KVP and OneSync changes. The test used temporary resources without txAdmin, connected players or a production database. The server and load generator shared the host. The [Linux results](performance-update.md) used a different machine and builds.

## Why the single-client result varied

The [previous Python comparison](benchmarks.md#loopback-http-controls) measured 243 → 223 requests/s. Before editing the server, the same timed Python client measured **163 and 134.5 requests/s for two byte-identical copies** of the `d1eaf6cb` baseline. Their connection-only p95 values were 15.01 and 15.13 ms. The older `18659eda` measured 129.5 requests/s and 15.15 ms. The independent Rust client measured 3,801 and 3,830 requests/s for the identical copies and 3,872 for the older build. Its connect p95 stayed below 0.17 ms for all three.

A single Python worker then opened a fresh IPv4 socket per request against one unchanged server. The worker sent the same HTTP/1.1 request with `Connection: close` and read through EOF. The control repeated this with a Python listener that accepted, read one request and returned a two-byte JSON object. Six groups of 80 sockets per mode followed one warm-up group. The order reversed after every group.

| Client connect operation | Rust listener p95 | Over 5 ms out of 480 | Python listener p95 | Over 5 ms out of 480 |
| --- | ---: | ---: | ---: | ---: |
| `settimeout(5)` then `connect` | 15.387 ms | 303 | 15.435 ms | 193 |
| `socket.create_connection(address, 5)` | 15.446 ms | 297 | 15.488 ms | 182 |
| Nonblocking `connect_ex` then `select` and `SO_ERROR` | 0.217 ms | 11 | 0.172 ms | 4 |
| Blocking connect, then set the I/O timeout | 0.130 ms | 0 | 0.130 ms | 0 |

The long waits occurred in the Windows Python client before sending the request. The control reproduces them without FXServer. It does not identify a particular Windows component or establish the cause of every historical throughput difference. The Windows benchmark now starts a nonblocking loopback connect, restores the socket timeout, waits for writability or failure with that timeout and checks the socket error. The original timed client remains available with `--legacy-connect`. Even with the updated client the identical copies measured 1,585.5 and 2,365.5 requests/s, with connect p95 of 0.202 and 0.195 ms. Occasional delayed completions can still affect Python throughput. Use the independent Rust client for the server comparison.

## What changed in the server

The TCP worker polls the first-byte read before setting up a timeout. If it needs to wait, the same read continues under the existing timeout and shutdown handling. HTTP, TLS and Mumble routing remains shared. HTTP/1.1 status replies stream the existing bytes in one chunk. The server records only original field names in one string, separated by the header delimiter. It builds the spelling map when a script requests headers and uses only values accepted by the HTTP parser. Once all buffered data is consumed it releases allocations larger than 8 KiB, including capacity hidden by an earlier pipelined request. The 512 KiB capture limit stays in place.

Each Lua VM uses one hash lookup for general native dispatch across the 385 bindings. The low 32 bits select the VM-local handler. The high 32 bits select the argument and result strings shared by equal signatures in the same dense array. The integer keys in that array never participate in hash lookup. The general dispatcher counts varargs with `select` to retain trailing nils and handles scalar types before checking vectors. The specialized native call paths keep their original result markers.

An earlier experiment skipped the scan for uppercase letters on direct convar hits. Mixed-case reads took 3.6% longer and lowercase misses took 5.7% longer. The final patch keeps the original convar lookup and string conversion checks. A separate control timed isolated operations, including reading a Lua table without calling a native. That loop also slowed down in an intermediate build. The VM was trying to decode unsupported numeric loops on each iteration. It now remembers the last rejected loop in the current Lua frame. It still runs the original instructions, checks the count hook and discards the marker on function entry and return. Only light C functions can take the shortcut for the original math library. See [the interpreter notes](../vendor/lua-src/README.md) for the guards.


## Memory and resource startup

The 16 server-only Lua probes all returned the same byte count within each build after a full collection. This saves **9,841 bytes per VM**, or about 1.20 MiB across 128 VMs. The other rows measure whole processes. USS counts physical pages unique to the process. Private bytes measure committed memory, including pages outside the working set. The working set includes shared pages.

The 128-resource test discarded one warm-up per launch order. It checked the startup markers and the resource list returned by `/info.json`, then sampled memory. The mixed test used 80 Lua resources, five Node workers and a two-second wait after readiness. It checked the commands in all five workers and the last Lua resource. The restart test required all 100 child loads to succeed. The last column counts pairs in which the updated process recorded a lower value. Percentages compare medians.

| Memory and startup | Before → after | Change | Lower after |
| --- | ---: | ---: | ---: |
| Lua heap per resource, bytes | 366,906 → 357,065 | −2.7% | 16/16 |
| 128 resources, USS (MiB) | 61.92 → 60.48 | −2.3% | 24/24 |
| Peak working set (MiB) | 71.84 → 70.28 | −2.2% | 24/24 |
| Private bytes (MiB) | 64.86 → 63.29 | −2.4% | 24/24 |
| Ready (ms) | 497.46 → 505.84 | +1.7% | 10/24 |
| Native registration (ms) | 225.80 → 229.62 | +1.7% | 12/24 |
| Mixed, server USS (MiB) | 44.60 → 43.60 | −2.2% | 8/8 |
| Mixed, Node USS (MiB) | 77.62 → 77.56 | −0.1% | 6/8 |
| Mixed, combined USS (MiB) | 122.27 → 121.22 | −0.9% | 8/8 |
| Mixed, ready (ms) | 1,430.85 → 1,414.04 | −1.2% | 5/8 |
| 100 stop/start cycles (ms) | 289.69 → 271.62 | −6.2% | 6/10 |
| Restart peak working set (MiB) | 13.69 → 13.51 | −1.4% | 8/10 |

The HTTP memory test started a new server per sample. It took readings after readiness, after a GET on each of 64 concurrent open connections and after a second GET on the same sockets. Each sample followed a 150 ms pause. The first request carried a one-byte or 60,000-byte `X-Long` value. The second always carried one byte. The driver verified success, response contents and socket identity. The incremental rows subtract each process's own idle USS before taking the median.

| 64 HTTP connections | Before → after | Change | Lower after |
| --- | ---: | ---: | ---: |
| 1 B, idle USS (MiB) | 1.75 → 1.75 | −0.3% | 6/16 |
| 1 B, open USS (MiB) | 2.79 → 2.78 | −0.5% | 11/16 |
| 1 B, reused USS (MiB) | 2.82 → 2.81 | −0.2% | 9/16 |
| 1 B, reused private bytes (MiB) | 4.30 → 4.28 | −0.4% | 10/16 |
| 1 B, reused minus idle USS (MiB) | 1.06 → 1.07 | +0.7% | 6/16 |
| 60,000 B, idle USS (MiB) | 1.76 → 1.75 | −0.2% | 9/16 |
| 60,000 B, open USS (MiB) | 7.67 → 5.19 | −32.3% | 16/16 |
| 60,000 B, reused USS (MiB) | 7.68 → 5.21 | −32.1% | 16/16 |
| 60,000 B, reused private bytes (MiB) | 15.15 → 8.25 | −45.5% | 16/16 |
| 60,000 B, reused minus idle USS (MiB) | 5.94 → 3.46 | −41.8% | 16/16 |

The 32.1% reduction is specific to the oversized-header test. With a one-byte value, total USS differed by less than 0.01 MiB and the median increment over idle was slightly higher. For resource startup, the updated server reached readiness earlier in 10 of 24 pairs. Native registration split 12/12. The 8.4 ms rise in median readiness is included in the comparison.

## TCP and HTTP

The Rust driver opened a new IPv4 loopback connection for every `GET /dynamic.json`. It verified HTTP 200, one complete chunk, the final chunk and EOF on every connection. Every body matched the reference bytes, including SHA-256 across builds. Each trial used 192 requests for one worker, 96 per worker for eight workers or 32 per worker for 32 workers. Four series with opposite launch orders alternated the order of the measured pairs after a warm-up. Tables show median trial throughput and the median of each trial's p95. The total timer ends at the final chunk. The throughput interval also covers EOF and driver overhead. Separate p95 values cannot be added.

| Workers | Requests/s | Change | Higher after | Connect p95 (µs) | First byte after connect p95 (µs) | Total p95 (µs) | Server cycles/request |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 3,250 → 3,295 | +1.4% | 46/64 | 175.9 → 169.9 | 137.6 → 134.7 | 303.2 → 297.5 | 538,218 → 527,104 |
| 8 | 15,028 → 15,009 | −0.1% | 28/48 | 244.8 → 248.7 | 465.4 → 465.2 | 658.8 → 656.3 | 619,292 → 612,704 |
| 32 | 14,290 → 14,469 | +1.3% | 29/48 | 278.4 → 277.6 | 3,076.4 → 3,132.1 | 3,279.2 → 3,329.2 | 640,200 → 627,272 |

Each build completed 98,304 measured requests. The server consumed fewer cycles per request in 52 of 64 single-worker pairs, 37 of 48 eight-worker pairs and 40 of 48 at 32 workers. At 32 workers the median trial p95 rose by 50 µs, even though 25 of the 48 paired p95 values were lower. At eight workers the throughput change was −0.1%.

The Python pair suite ran seven HTTP trials per launch order. Keep-alive trials reused a connection per worker within the trial. Fresh trials opened one connection per request. All expected connection lifetimes matched. In the established control, warmed sockets stayed open between trials. Each trial used 1,024 requests. Python and the server shared the machine.

| Python HTTP | Workers | Requests/s | Change | Higher after | Total p95 (ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Keep-alive | 1 | 5,423 → 5,400 | −0.4% | 5/14 | 0.216 → 0.220 |
| Keep-alive | 8 | 6,982 → 6,977 | −0.1% | 6/14 | 2.179 → 2.149 |
| Keep-alive | 32 | 6,272 → 6,345 | +1.2% | 9/14 | 10.377 → 10.216 |
| Fresh | 1 | 1,691 → 1,614 | −4.6% | 5/14 | 0.553 → 0.554 |
| Fresh | 8 | 4,286 → 4,223 | −1.5% | 6/14 | 2.579 → 2.645 |
| Fresh | 32 | 3,875 → 3,687 | −4.9% | 4/14 | 12.756 → 17.071 |
| Established | 1 | 5,218 → 5,243 | +0.5% | 24/32 | 0.214 → 0.214 |
| Established | 8 | 6,510 → 6,520 | +0.1% | 17/32 | 2.380 → 2.363 |
| Established | 32 | 6,210 → 6,230 | +0.3% | 17/32 | 9.941 → 9.785 |

The following timing control used the same status request with a separate connect timer. It includes eight measured pairs with the original driver and 16 with the updated driver. Each cell compares server builds using the **same client**. Changes between rows also include changes to the client.

| Timed connection | Workers | Requests/s | Connect p95 (ms) | Request after connect p95 (ms) | Total p95 (ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Original | 1 | 435 → 361 | 14.922 → 14.937 | 0.611 → 0.643 | 15.525 → 15.571 |
| Original | 8 | 3,726 → 3,526 | 1.740 → 1.739 | 1.677 → 1.733 | 3.004 → 3.057 |
| Updated | 1 | 1,836 → 1,978 | 0.221 → 0.222 | 0.331 → 0.331 | 0.547 → 0.542 |
| Updated | 8 | 3,770 → 3,726 | 1.656 → 1.645 | 1.746 → 1.711 | 2.963 → 2.955 |

With the same updated executable, changing the client cut single-worker connect p95 from 14.937 to 0.222 ms. The pair suite and the separate timer disagreed on single-worker throughput. At 32 workers the pair suite recorded p95 above 20 ms in 3/14 baseline trials and 7/14 updated trials. The four-process repeat below tests this variability.

### Same-build controls

The Windows Python client repeated the pair suite's fresh connections with four processes, two copies per build. All four started the full set of Lua fixtures and matched all 13 checksums. The driver rotated the first process and reversed the order every four rounds. Each cell gives median requests/s and p95 in ms over 16 trials.

| Workers | Before | Identical copy | Updated | Identical copy |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 2,441 / 0.473 | 2,215 / 0.483 | 2,462 / 0.481 | 2,485 / 0.471 |
| 8 | 4,372 / 2.527 | 4,368 / 2.539 | 4,413 / 2.502 | 4,387 / 2.540 |
| 32 | 4,213 / 11.520 | 4,197 / 11.757 | 4,193 / 11.580 | 4,178 / 11.611 |

The repeat did not reproduce the large 32-worker latency difference. Single-worker throughput varied by over 9% even between the two identical baseline processes. Together with the Rust driver's measurements, this limits how much of the original drop can be attributed to the server. No independent load generator or real FiveM client was used.

### Lua HTTP handler

Eight alternating pairs of 5,000 keep-alive requests to a Lua handler measured 4,190 → 4,159 requests/s (−0.7%), with p99 of 0.364 → 0.360 ms. Median process CPU time per batch fell from 0.773 to 0.742 seconds. All 16 processes passed the four delayed and empty body checks, including a binary NUL and chunked framing. The same socket handled all requests within each timed batch.

## Lua calls

The longer control restricted the load generator and its children to three logical CPUs. It ran 216 batches per build and probe. The hash workload ran 75,000 iterations, integer convars 50,000 and simulation 100,000. The remaining probes used 5,000 iterations. The general probe calls both `GetEntityHealth` and `GetEntityType` by hash with an integer result marker and handle zero. These timings describe missing handles only.

| Fixed affinity | Before → after (ms) | Change | Checksum |
| --- | ---: | ---: | ---: |
| hash | 6.594 → 5.660 | −14.2% | 747985953 |
| convar | 13.478 → 12.292 | −8.8% | 1200000 |
| simulation | 4.372 → 4.356 | −0.4% | 1946225535 |
| named | 7.502 → 7.522 | +0.3% | 909119189 |
| hashed | 8.870 → 8.875 | +0.1% | 909124189 |
| general | 16.382 → 14.279 | −12.8% | 5000 |

The standard suite collected 18 batches per build and probe, nine in each launch order. The named and hashed workloads use 500 iterations. All 13 standard and six extended checksums matched in every batch.

| Standard | Before → after (ms) | Change | Checksum |
| --- | ---: | ---: | ---: |
| arithmetic | 0.139 → 0.125 | −10.7% | 1097952912 |
| hash | 2.250 → 1.904 | −15.3% | 249328651 |
| convar | 6.740 → 6.142 | −8.9% | 600000 |
| state | 2.125 → 1.769 | −16.8% | 25000 |
| simulation | 1.119 → 1.068 | −4.5% | 1420646235 |
| named | 0.774 → 0.781 | +0.9% | 735157013 |
| hashed | 0.900 → 0.930 | +3.4% | 735157513 |
| registry | 21.636 → 20.636 | −4.6% | 155000 |
| kvp | 4.125 → 3.910 | −5.2% | 165000 |
| kvpmutation | 13.432 → 13.098 | −2.5% | 2001000 |
| kvpscan | 3.328 → 3.188 | −4.2% | 1493693568 |
| files | 315.965 → 304.821 | −3.5% | 22000 |
| password | 306.078 → 306.463 | +0.1% | 3 |

Medians across the nine batches within each process also favored the updated general dispatcher in 24/24 pairs, the hash lookup in 24/24 and the integer convar lookup in 23/24. Named and specialized hash calls had small increases in the longer control, with larger differences in the short standard batches. These results do not establish a general Lua speedup.

## Earlier comparison on the same host

Before the three Windows installer and component verification commits arrived on `dev`, the same patch was also measured against `05d5a4ec`. The two sets of timings are kept separate. The earlier series used half as many native TCP, HTTP memory and established trials.

- The 128-resource USS fell from 61.88 to 60.65 MiB in 24/24 pairs. The 64 reused sockets with large headers fell from 7.52 to 5.02 MiB. With small headers, total USS rose from 2.81 to 2.96 MiB while idle USS rose from 1.71 to 1.90 MiB. After subtracting idle memory, the small-header medians were 1.08 and 1.06 MiB.
- Combined USS in the mixed test fell from 122.31 to 121.60 MiB. Readiness took 1,547 → 1,588 ms. The 100 restarts took 296 → 285 ms.
- The Rust driver measured 2,876 → 2,889 requests/s with one worker, 14,431 → 14,729 with eight and 13,319 → 12,918 with 32. The 32-worker p95 rose from 3.775 to 3.939 ms. The Python single-worker pair suite fell from 1,812 to 1,564 requests/s. Reversing the launch order changed the direction of that difference.
- Named and hashed Lua batches on the fixed CPUs took 8.733 → 8.290 and 10.094 → 9.710 ms. All Lua checksums and HTTP response checks passed.

## Verification

The code changes are in `a7167147` on `dev`. Formatting and Clippy passed. Both debug and release ran 693 tests successfully with 142 ignored and zero failures per profile. The 51 Python tests passed, including the two Windows benchmark socket tests and six trace comparator tests. The inventory verified 385 native hashes, four aliases and 78 RPC entries. The debug smoke test produced all 63 scenarios and six groups. All 63 recorded scenarios matched between the baseline and updated Rust release logs. A new stock FXServer or live-player comparison was outside these tests.

The tests cover all native dispatch slots, unknown hashes and the 32/33 argument boundary with trailing nils. They also cover numeric loops with count hooks, fragmented and pipelined requests, user-supplied header spelling, TLS and Mumble routing, idle connections and shutdown while responses are pending.

```powershell
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo test --release --locked
python -B -m unittest discover -s tests -p test_native_parity.py
python -B tools/native_inventory.py
$env:FXSERVER_RUST_BIN = (Resolve-Path .\update.exe).Path
python -B -m unittest discover -s tests -p test_*.py
"quit" | cargo run --locked -- tests/native-parity.toml
"quit" | .\before.exe tests/native-parity.toml *> before-trace.log
"quit" | .\update.exe tests/native-parity.toml *> update-trace.log
python -B tools/native_parity.py before-trace.log update-trace.log
```

## Reproduce the comparison

Use Windows x64, Node on PATH, psutil, the same OneSync dictionary for both runs and Python with assertions enabled. Build `10dbe421` and `a7167147` with `cargo build --release --locked --bin fxserver-rust` in separate target directories. Copy the results to `before.exe` and `update.exe` in the working directory. Check both SHA-256 values and the [16-resource heap probe](benchmarks.md#lua-resource-memory-on-windows) before timing. A preliminary build reused the same Cargo artifact for both inputs. That run was discarded.

From the repository root, use the updated drivers for both releases. Run the following sequentially. Run the first fixed-affinity Lua pass before `native1` and the second after `native1r`. The two independent launch orders have separate warm-ups.

```powershell
python -B tools/benchmarks/tcp_phases.py native1.json before.exe update.exe --workers 1 --rounds 16 --count 192
python -B tools/benchmarks/tcp_phases.py native8.json update.exe before.exe --workers 8 --rounds 12 --count 96
python -B tools/benchmarks/tcp_phases.py native32.json before.exe update.exe --workers 32 --rounds 12 --count 32
python -B tools/benchmarks/resource_startup.py memory.json before.exe update.exe --cases lua128 --rounds 12 --process-memory
python -B tools/benchmarks/http_stability.py connection.json before.exe update.exe --connection-memory
python -B tools/benchmarks/rust_pair_benchmark.py forward.json before.exe update.exe
python -B tools/benchmarks/rust_pair_benchmark.py reverse.json update.exe before.exe
python -B tools/benchmarks/tcp_phases.py native32r.json update.exe before.exe --workers 32 --rounds 12 --count 32
python -B tools/benchmarks/tcp_phases.py native8r.json before.exe update.exe --workers 8 --rounds 12 --count 96
python -B tools/benchmarks/tcp_phases.py native1r.json update.exe before.exe --workers 1 --rounds 16 --count 192
python -B tools/benchmarks/resource_startup.py memory-reverse.json update.exe before.exe --cases lua128 --rounds 12 --process-memory
python -B tools/benchmarks/http_stability.py fresh.json before.exe update.exe
python -B tools/benchmarks/http_stability.py legacy.json before.exe update.exe --legacy-connect
python -B tools/benchmarks/node_memory.py before.exe update.exe --rounds 8
python -B tools/benchmarks/runtime_paths.py restart.json before.exe update.exe --cases restart --rounds 10
python -B tools/benchmarks/http_stability.py fresh-reverse.json update.exe before.exe
python -B tools/benchmarks/http_stability.py established.json before.exe update.exe --established
python -B tools/benchmarks/http_stability.py connection-reverse.json update.exe before.exe --connection-memory
python -B tools/benchmarks/tcp_phases.py native32s.json before.exe update.exe --workers 32 --rounds 12 --count 32
python -B tools/benchmarks/tcp_phases.py native8s.json update.exe before.exe --workers 8 --rounds 12 --count 96
python -B tools/benchmarks/tcp_phases.py native1s.json before.exe update.exe --workers 1 --rounds 16 --count 192
python -B tools/benchmarks/http_stability.py established-reverse.json update.exe before.exe --established
python -B tools/benchmarks/tcp_phases.py native1t.json update.exe before.exe --workers 1 --rounds 16 --count 192
python -B tools/benchmarks/tcp_phases.py native8t.json before.exe update.exe --workers 8 --rounds 12 --count 96
python -B tools/benchmarks/tcp_phases.py native32t.json update.exe before.exe --workers 32 --rounds 12 --count 32
```

For the Lua passes, run the [fixed-affinity script](benchmarks.md#reproduce-the-memory-comparison) with its iteration overrides set to `{"hash": 75000, "simulation": 100000, "convar": 50000}` and the workload list set to `["hash", "convar", "simulation", "named", "hashed", "general"]`. Use logical CPUs 6, 8 and 10 on this host. Each pass launched 12 processes per release, alternating their order. Each process measured nine batches per workload.

To repeat the historical control, build `18659eda` as `parent.exe`, build `d1eaf6cb` as `before.exe` and make an identical copy as `mirror.exe`. Run the following commands with the current tools. The standalone socket experiment used the four connection methods above on `127.0.0.1`, set a five-second I/O timeout and enabled TCP_NODELAY. Read the full response through EOF on every connection. Compute connect p95 from the 456th of 480 sorted intervals in each group.

```powershell
python -B tools/benchmarks/http_stability.py legacy-copies.json before.exe parent.exe mirror.exe --legacy-connect
python -B tools/benchmarks/http_stability.py copies.json before.exe mirror.exe
python -B tools/benchmarks/tcp_phases.py native-copies.json parent.exe before.exe mirror.exe --workers 1 --rounds 6 --count 128
```

### Four-process repeat

Save the following script outside the repository. Run it from the repository root with `python -B copies.py .` when `before.exe` and `update.exe` are in that directory. The four processes keep all the standard Lua resources loaded. Each round rotates the first process and every four rounds reverses the order.

```python
from contextlib import ExitStack
from pathlib import Path
from statistics import median
import hashlib
import json
import shutil
import sys
import tempfile

sys.path.insert(0, "tools/benchmarks")
import server_benchmark as bench

folder = Path(sys.argv[1]).resolve()
labels = ["before", "update", "latest", "mirror"]
trials = {}
with tempfile.TemporaryDirectory() as work, ExitStack() as stack:
    servers = {}
    checksums = {}
    for i, label in enumerate(labels):
        source = folder / ("before.exe" if label in ("before", "mirror") else "update.exe")
        binary = Path(work) / (label + ".exe")
        shutil.copyfile(source, binary)
        assert hashlib.sha256(source.read_bytes()).digest() == hashlib.sha256(binary.read_bytes()).digest()
        root = Path(work) / f"case-{i}"
        root.mkdir()
        names = bench.write_fixtures(root, bench.PROBES)
        server, _ = bench.launch(stack, binary, root, names, "unused-local-marker", False)
        servers[label] = server
        for probe in bench.PROBES:
            for _, value in server.lua_samples(probe):
                assert checksums.setdefault(probe, value) == value
        print("ready", label, flush=True)
    for count, width in [(192, 1), (40, 8), (16, 32)]:
        rows = trials[str(width)] = {label: [] for label in labels}
        for server in servers.values():
            bench.http_trial(server.port, width, 8, True)
        for i in range(16):
            p = i % 4
            order = labels[p:] + labels[:p]
            for label in order if i % 8 < 4 else order[::-1]:
                sample = bench.http_trial(servers[label].port, width, count, True)
                assert sample["connections_closed"] == sample["requests"] == width * count
                rows[label].append(sample)
        for label, series in rows.items():
            print(width, label, [round(median(r[k] for r in series), 3) for k in ("req_per_sec", "p95_ms")], flush=True)
(folder / "copies.json").write_text(json.dumps(trials, indent=2))
```

For the Lua HTTP handler, run `python -B tests/resource_http_body_probe.py before.exe update.exe update.exe before.exe` four times. Record the 5,000-request samples after each 20-request warm-up. The driver also verifies empty and delayed request bodies with both content length and chunked framing.
