# ESX startup on Windows

## Reproduction

Build `c897117` and `6d467a9` on the same host with `cargo build --release --locked`. Copy the executables to `before.exe` and `compact.exe` outside the repository. The labels in the [raw measurements](observations/2026-12-15/esx-startup.json) use these file names. Verify the SHA-256 digests before reusing a binary.

Use all 18 core resources from [ESX Legacy 1.16.4](https://github.com/esx-framework/esx_core/releases/tag/1.16.4) at `03c3fc7cf41c91663d24b55b7989bc12e39ebc98`. The shipped es_extended manifest and banner still say 1.16.3. Add [OxMySQL 2.15.0](https://github.com/overextended/oxmysql/releases/tag/v2.15.0), spawnmanager from cfx-server-data `bb4991a`, system chat from Windows artifact 38790 and the two fixtures under `tests/fixtures` listed below. Run the Rust server directly with Node 26.15.0 and an isolated MariaDB 13.1.2 instance on loopback. Nothing here compares against a stock server.

For each binary and pair, import the release's `legacy.sql` into a new disposable utf8mb4 schema, with a matching local account. Start in an empty directory with the following TOML, adjusting absolute paths. Use a private, temporary `run.cfg` with the local mysql_connection_string, OneSync on, `set audit_framework es_extended` and ESX command grants for add_ace, add_principal, remove_principal and stop. Ensure chat, spawnmanager, oxmysql, esx_lib, es_extended, [core], framework_exports and framework_sql_probe in that order. Keep credentials outside the repository.

```toml
bind = "127.0.0.1:0"
resources_dir = "D:/bench/resources"
system_resources_dir = "D:/bench/system_resources"
json_decode_bytes = { es_extended = 1300000 }
local_game = true
local_builtin_resources = false
local_onesync = true
local_onesync_big = true
local_onesync_extended_ids = true
onesync_dictionary = "D:/bench/onesync-dictionary.bin"
local_oxmysql = true
node_executable = "C:/Program Files/nodejs/node.exe"
```

Set `FXSERVER_STARTUP_PROFILE=1` for the process. Run each executable with `server.toml +exec run.cfg`, quit cleanly and relaunch with the same directory and schema. Alternate which binary goes first. First launch means new server state, KVP and database schema. Windows filesystem caches were left intact. No txAdmin dashboard setup, package installation, machine reboot or signed client connection was timed.

Measure launch through the first successful GET of `/info.json`, then through the ESX initialized line separately. Use the process counters from `tools/benchmarks/resource_performance.py`. Sample Node separately after the first status response and four seconds later. Measure Rust idle cycles over the next second and record peak working set. Children and MariaDB are excluded from Rust counters. Peaks occur at different times and should not be added. Record 250 sequential GETs to `/dynamic.json` over one newly warmed connection and check zero clients on every response.

Check all four export assertions, the unemployed grade against SQL, and the jobs and completion markers. In the disposable fixture, also run a scalar query and a create, insert, read, update and delete round trip against a dedicated test table 3.2 seconds after MySQL readiness. At 4.1 seconds enumerate the resource states. These probe timers are independent of the ESX initialization metric. The status route includes synthetic hardcap in addition to the 23 started resources. Whitelist logging had no webhook.

## What changes on a restart

Each fresh pair ran the ESX migrations through 1.16.0, four catalog checks and multicharacter schema setup. Each restart reused the migrated database and persisted resource state. The startup profile only measures synchronous resource stages. Database work, waiting for Node, asynchronous scripts and launch overhead can fall outside those stages. The first status response alone cannot establish gameplay readiness.

The new host sends the checked UTF-8 database bundle as a length-delimited payload over the existing pipe. The isolated VM receives the same source and filename. Connection settings stay in the private control message. Large default JSON documents borrow unescaped text and use contiguous object fields during conversion. Sorting and retaining the last duplicate key preserves the previous map behavior. Invalid input and reserved JSON keys fall back to the original decoder. Resource scripts remain text-only and are read on every start. Only fixed built-in wrappers reuse compiled bytecode. Lua closures and resource state remain VM-local.

## Measurements

The release comparison covers five alternating pairs with profiling and five more with profiling disabled and the initial order reversed. Each pair includes a first launch and a restart of each binary. All 40 launches passed the resource, framework and SQL checks. The main table uses only unprofiled medians. CPU means millions of process cycles, not utilization. Node peak is the high-water mark four seconds after the status check.

| Metric | First before | First candidate | Restart before | Restart candidate |
| --- | ---: | ---: | ---: | ---: |
| First status response, ms | 777.88 | 713.35 | 735.84 | 742.37 |
| ESX initialized, ms | 2442.00 | 2356.39 | 2304.29 | 2255.90 |
| Rust CPU through status, Mcycles | 1855.27 | 1793.26 | 1824.25 | 1818.44 |
| Rust CPU through ESX initialization, Mcycles | 2145.81 | 2065.74 | 2076.99 | 2053.55 |
| Node CPU at status, Mcycles | 695.52 | 685.05 | 672.26 | 680.02 |
| Rust peak, MiB | 44.68 | 41.61 | 44.61 | 41.65 |
| Node peak, MiB | 66.50 | 59.63 | 66.39 | 59.54 |
| Rust idle Mcycles/s | 37.09 | 37.29 | 37.44 | 38.31 |
| Sequential requests/s | 5224 | 5239 | 5156 | 5206 |
| Sequential p95, ms | 0.231 | 0.235 | 0.234 | 0.233 |

The first-start penalty measured by the difference of ESX medians shrank from 137.71 to 100.49 ms. Cold HTTP readiness was 3.3% slower with profiling enabled and 8.3% faster without it. Restart HTTP readiness was 0.9% slower without profiling. The host was shared and one baseline restart took 2219 ms to respond. Samples include outliers. The observed variability and the remaining work below preclude a general no-regression claim.

| Profiled stages, ms | First before | First candidate | Restart before | Restart candidate |
| --- | ---: | ---: | ---: | ---: |
| All measured resource stages | 318.30 | 251.94 | 356.47 | 262.40 |
| Native registration | 68.47 | 55.69 | 83.72 | 60.63 |
| Scripts | 138.02 | 118.74 | 160.75 | 117.23 |
| Assets | 82.67 | 69.79 | 94.60 | 72.31 |

## Independent controls

Run `tools/benchmarks/rust_pair_benchmark.py` with both binary orders as in the README. Each of the 13 Lua checksums matched across builds and orders. Each HTTP row combines 14 trials. Throughput and p95 are separate medians.

| Connections | Before req/s | Candidate req/s | Before p95 ms | Candidate p95 ms |
| --- | ---: | ---: | ---: | ---: |
| Keep-alive 1 | 3989 | 4631 | 0.2471 | 0.2577 |
| Keep-alive 8 | 6175 | 6187 | 2.5114 | 2.5050 |
| Keep-alive 32 | 5791 | 5621 | 11.3145 | 11.8697 |
| New TCP 1 | 228 | 198 | 16.0523 | 16.0284 |
| New TCP 8 | 3802 | 3786 | 2.9762 | 3.0679 |
| New TCP 32 | 3500 | 3290 | 13.8171 | 13.7096 |

The short tests run the Lua workload at launch before switching to the other process. Named and hashed timings rose from 1.145 to 1.240 and 1.059 to 1.441 ms. In the reverse run the candidate also took 563 ms for files versus 405 ms on the baseline. To reduce order effects, repeat with 12 alternating process pairs using the following command and repeat in reverse order with the benchmark shell restricted to logical processor 10.

```powershell
python -B tools/benchmarks/http_stability.py "$out/longlua.json" "$out/compact.exe" "$out/before.exe" --lua-control --native-iterations 10000 --lua-cases arithmetic simulation named hashed hash convar state registry kvp kvpmutation kvpscan
```

Median milliseconds per batch, 108 samples per cell. Named and hashed cases use 10,000 iterations each. All 11 checksums matched in both controls.

| Workload | Before | Candidate | Pinned before | Pinned candidate |
| --- | ---: | ---: | ---: | ---: |
| arithmetic | 0.1720 | 0.1704 | 0.2043 | 0.2132 |
| simulation | 1.1227 | 1.1976 | 1.3087 | 1.3373 |
| named | 15.5039 | 15.6534 | 15.6604 | 15.8514 |
| hashed | 18.7256 | 18.3931 | 19.1044 | 18.3531 |
| hash | 2.2390 | 2.3338 | 2.3918 | 2.4951 |
| convar | 7.2569 | 7.3361 | 7.5150 | 7.4110 |
| state | 2.1197 | 2.2492 | 2.2366 | 2.3161 |
| registry | 20.5560 | 21.3112 | 20.6782 | 21.4614 |
| kvp | 4.3168 | 4.3573 | 4.3811 | 4.4373 |
| kvpmutation | 13.5088 | 13.7542 | 13.6433 | 13.6936 |
| kvpscan | 3.3483 | 3.4559 | 3.5187 | 3.5197 |

A separate unprofiled repeat used three alternating pairs, six idle seconds and 2,500 sequential GETs per run. All 12 additional launches passed the same checks. Rust idle Mcycles/s changed from 36.94 to 35.05 on first starts and 37.82 to 35.43 on restarts. Throughput fell from 5170 to 5066 and 5276 to 5163 requests/s, respectively. Both p95 values rose by about 0.008 ms. The raw `extended_idle` rows normalize idle cycles to one second.

## Follow-up priorities

1. Measure the actual txAdmin process tree from dashboard launch to the child listening and the ESX banner. Separate portable runtime installation and verification from script startup. A restart can skip dashboard setup entirely. The available local txAdmin log had no es_extended marker, so it cannot establish the cause of the reported delay.
2. Isolate name lookup and registry iteration with identical VM fixtures. Named, state, hash and registry timings rose in both longer controls. Compare instruction and allocation counts before changing the dispatch layout.
3. Split TCP connection setup, request processing and shutdown timing. A single worker opening fresh connections had roughly 16 ms p95 on both binaries while established loopback connections responded in fractions of a millisecond. Compare a second host before attributing the difference to server code.

Both debug and release workspace runs passed 544 tests each, with 86 ignored per run. Eleven opt-in Node, bridge and managed tests passed separately. Formatting, Clippy, 63 Lua smoke values, inventory, Node events and the vMenu bridge passed. Python reported 28 passes and 8 skips. No live client or stock parity claim follows from these checks.
