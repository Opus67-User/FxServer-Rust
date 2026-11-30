# FxServer-Rust

FxServer-Rust is a Rust foundation for a FiveM server implementation. The current
milestone provides an asynchronous HTTP status service, resource discovery,
and opt-in startup for Lua 5.4 server scripts. FiveM client connections and game
synchronization are future milestones.

## Run locally

Build with stable Rust and a C toolchain for your target. The build compiles the
bundled Lua 5.4 sources. Run this command from the repository root.

```sh
cargo run --locked
```

The default listener is `127.0.0.1:30120`. Open the
[server information endpoint](http://127.0.0.1:30120/info.json) while the server
is running. Set `start_resources = ["example"]` to run the bundled sample and
list it in the response. Press Ctrl+C to stop the server.

To select a different configuration, pass its path after Cargo's argument
separator. Add `--release` for an optimized build.

```sh
cargo run --locked --release -- path/to/server.toml
```

## Configuration

The server reads [`server.toml`](server.toml) at startup. Omitted settings use the
defaults below. Unknown top-level keys and player limits outside 1–2049 cause
startup to fail with an error.

| Setting | Default | Purpose |
| --- | --- | --- |
| `bind` | `127.0.0.1:30120` | IP address and TCP port for the HTTP listener. Use port `0` to let the operating system choose a free port. |
| `hostname` | `default FXServer` | Server name in the status response. |
| `gametype` | Unset | Game mode label in the status response, empty when unset. |
| `mapname` | Unset | Map label in the status response, empty when unset. |
| `max_clients` | `30` | Player capacity advertised by the status endpoints. |
| `resources_dir` | `resources` | Directory containing resource folders. Relative paths are resolved from the config file's directory. |
| `start_resources` | `[]` | Names of local resources to start in the order listed. |
| `convars` | `{}` | Startup variables exposed to resource scripts as string values. |
| `resource_write_permissions` | `{}` | Explicit cross-resource write grants. Each key is the calling resource and each value lists writable target resources. |

Resource discovery looks for `fxmanifest.lua` or the legacy `__resource.lua` in
resource folders directly below the root or inside bracketed category folders
such as `[local]`. The scan visits categories breadth first. If a resource
name appears twice in one scan root, the first directory takes precedence and
the server logs both paths. The server also scans an existing
`citizen/system_resources` directory next to the configured resource root.
[Cfx.re resource scanner](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerResourceList.cpp)

## Lua resource startup

Set `start_resources` in [`server.toml`](server.toml) to enable the bundled
example.

```toml
start_resources = ["example"]
```

Run `cargo run --locked` again. The example logs its name and state using
`GetCurrentResourceName()` and `GetResourceState()` from its startup script. After successful startup, `GET /info.json` includes
`example` in the `resources` array.

Resource discovery reads each manifest in a separate Lua VM. Startup runs the
`shared_script` and `shared_scripts` entries first, then the `server_script`
and `server_scripts` entries, preserving declaration order within each group.
The runtime logs script errors and attempts the subsequent scripts. Use
explicit local paths or patterns such as `scripts/*.lua`, `scripts/a?.lua`,
and `scripts/**/*.lua`. Each pattern expands in lexical path order. A file
matched by separate declarations runs once for each declaration.
An explicit reference such as `@other_resource/scripts/init.lua` loads a Lua
file from a discovered resource into the declaring resource's VM. The
referenced resource can be stopped.
Each VM has a 16 MiB memory limit and a one-million-instruction
budget. Each Lua source file may be up to 1 MiB, with up to 128 script declarations
per manifest. Tables can use metatables with regular metamethods. Garbage-collection
finalizers are disabled to keep Lua callbacks within the instruction budget. The
runtime executes top-level code at startup. Timers, events,
and additional script runtimes are future milestones.

### Resource natives

| Native | Result |
| --- | --- |
| `GetCurrentResourceName()` | Name of the resource that owns the running script. |
| `GetResourceState(name)` | `starting` while the named resource runs its startup scripts, `started` after startup, `stopped` for a discovered resource that has yet to start, or `missing` for an unknown name. Resolves `provide` aliases. |
| `GetNumResources()` | Count of all discovered resources, including stopped resources. Refreshes the enumeration snapshot shared by resource Lua VMs. |
| `GetResourceByFindIndex(index)` | Name at a zero-based index in that snapshot. Returns `nil` before the first refresh or when the index is out of range. |

Resource enumeration follows the Windows 38781 registry iteration order for
the same discovery sequence. [Live comparison results](docs/native-compatibility.md#live-comparison-on-windows)
[Cfx.re resource native handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/ResourceScriptFunctions.cpp) · [Cfx.re resource manager](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/ResourceManager.cpp)

### Resource metadata and files

| Native | Lua result |
| --- | --- |
| `GetNumResourceMetadata(name, key)` | Number of entries for the exact metadata key. Returns `0` for an unknown resource or key. |
| `GetResourceMetadata(name, key, index)` | Metadata string at the zero-based index, or `nil` if absent. |
| `GetResourcePath(name)` | Physical resource directory path, or `nil` for an unknown resource. |
| `LoadResourceFile(name, file)` | File contents as a binary Lua string, or `nil` if unavailable. |
| `SaveResourceFile(name, file, data, length)` | Integer `1` on success or `false` on failure. A length of `-1` or `0` writes the bytes before the first NUL. Positive lengths can write embedded NUL bytes. |

Scripts can read files in discovered resources and write files in their own
resource. To grant `resource_a` write access to `resource_b`, add this table to
the startup configuration.

```toml
[resource_write_permissions]
resource_a = ["resource_b"]
```

File access is confined to the resolved resource directory. Writes require an
existing parent directory. Reads are bounded by the Lua memory limit.
[Cfx.re metadata and file native handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/MetadataScriptFunctions.cpp)

### Console variable natives

Use the optional `[convars]` table to expose values to startup resource scripts.

```toml
[convars]
feature_enabled = "true"
custom_limit = "24"
```

Names are ASCII case-insensitive. The server populates `sv_hostname`,
`gametype`, `mapname`, and `sv_maxclients` from the corresponding top-level
settings, which take precedence over entries in the `[convars]` table. Every
started resource reads the same startup values.

| Native | Lua result |
| --- | --- |
| `GetConvar(name, default)` | The configured string or the default converted to a string. A missing variable with an omitted default returns `nil`. |
| `GetConvarInt(name, default)` | The signed 32-bit decimal prefix of the value, or the default if the value is missing, invalid, or out of range. The strings `true` and `false` map to `1` and `0`. |
| `GetConvarFloat(name, default)` | A decimal or hexadecimal floating-point prefix rounded to 32 bits and returned as a Lua float. Missing or unparseable values and range errors use the float default. An omitted default yields `0.0`. |
| `GetConvarBool(name, default)` | Lua `false` for zero and integer `1` for a nonzero parsed value. A missing or invalid value uses the low byte of the default argument, returning `false` for zero or that byte as an integer. |

The implementation covers named Lua getters on the startup table. All
console variable scenarios in the live probe matched the stock executable.
Interactive console changes, listeners, and per-resource access controls
remain pending.
[Cfx.re console native handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/ConsoleScriptFunctions.cpp) · [Cfx.re Lua return conversion](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/include/ScriptInvoker.h)

### Server runtime natives

| Native | Lua result on FXServer |
| --- | --- |
| `IsDuplicityVersion()` | Integer `1`, which is truthy in Lua. |
| `GetGameBuildNumber()` | Integer `0` in Windows FXServer build 38781, including with `sv_enforceGameBuild 3258`. |
| `GetGameName()` | String `"fxserver"`. |
| `GetGameTimer()` | Elapsed server time as a Lua integer in milliseconds. Resource VMs read the same monotonic clock. |
| `GetHashKey(model)` | Signed 32-bit Jenkins one-at-a-time hash of the model name, with ASCII case folding and C-string termination. |
| `GetInstanceId()` | Opaque integer from 0 through 32767, fixed for the lifetime of the Lua resource VM. |

The Lua test expectations are derived from the generated wrappers in Windows
FXServer artifact 38781 and the corresponding Cfx.re source. The tests cover
server return types, input coercion, null argument errors, signed hash results,
and non-ASCII bytes. All runtime identity and hash scenarios in the live
probe matched the stock executable.
[FXServer artifact](https://runtime.fivem.net/artifacts/fivem/build_server_windows/master/38781-8cbec36a01aedf659430869cddaee6ac1c949d08/server.7z) · [Cfx.re source revision](https://github.com/citizenfx/fivem/tree/8cbec36a01aedf659430869cddaee6ac1c949d08)

### Native parity probe

The [native parity probe](tests/fixtures/native_parity/) exercises server
identity, hashing, the timer, Lua instance IDs, resource enumeration,
metadata and file reads, and console variable reads.

```sh
cargo run --locked -- tests/native-parity.toml
```

For the same probe on stock FXServer build 38781, place `native_parity` and
`native_parity_stopped` in its resources directory. Run the following server
commands in order.

```text
set fxserver_rust_parity_value "-17suffix"
set parity_decimal "  -12.5suffix"
set parity_hex "0x1.8p+2suffix"
set parity_hex_invalid "0x"
set parity_hex_negative_zero "-0x.z"
set parity_hex_above_midpoint "0x1.00000100000000000001p0"
set parity_hex_below_midpoint "0x1.000002ffffffffffffffp0"
set parity_underflow "1e-60"
set parity_subnormal "1e-44"
set parity_overflow "1e80"
set parity_nan "NaN(payload)"
set parity_infinity "-Infinitytail"
ensure native_parity
```

Capture each server's console output as a separate UTF-8 log. For a matched
registry, create a temporary Rust data directory with `native_parity` and
`native_parity_stopped` inside `resources` and copy the reference build's
`citizen/system_resources` directory alongside `resources`. Copy
`tests/native-parity.toml` there, change its `resources_dir` to `"resources"`,
and pass that copy as the Rust server's configuration path. The probe logs
the Lua type and value of each scenario. It encodes
string values as hexadecimal bytes so their content survives console logging.

```sh
python tools/native_parity.py stock.log rust.log
```

The comparison checks completeness and equality across the recorded scenarios.
The [compatibility inventory](docs/native-compatibility.md) tracks the full
Lua surface and the reference build.

## HTTP endpoints

All four routes return JSON. The three `.json` routes use FiveM endpoint names.
[FiveM status endpoint reference](https://docs.fivem.net/docs/server-manual/proxy-setup/).

| Route | Response |
| --- | --- |
| `GET /healthz` | `{"status":"ok"}` when the HTTP service responds. |
| `GET /info.json` | Build identity, advertised convars, version checksum, and a resource list containing `hardcap` and started resources. |
| `GET /dynamic.json` | Server name, game mode, map label, advertised capacity, player count, and `iv` matching the info version. The prototype reports zero connected players. |
| `GET /players.json` | An empty JSON array in this milestone. |

You can also query the server from PowerShell.

```powershell
Invoke-RestMethod http://127.0.0.1:30120/info.json
```

## Performance benchmark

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
[benchmark runner](tools/server_benchmark.py) was identical for all four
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
[Compatibility status](docs/native-compatibility.md)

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


### Repeat benchmark on the same Windows host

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
Windows reproduction commands above, substituting each executable in
turn and keeping the results from both launch orders.

## Repository layout

| Path | Responsibility |
| --- | --- |
| [`src/main.rs`](src/main.rs) | Command-line arguments and application entry point. |
| [`src/config.rs`](src/config.rs) | Configuration loading, defaults, validation, and path resolution. |
| [`src/resources.rs`](src/resources.rs) | Filesystem discovery of resource manifests. |
| [`src/server/mod.rs`](src/server/mod.rs) | Server startup, listener binding, and shutdown. |
| [`src/server/status.rs`](src/server/status.rs) | HTTP routes and JSON status responses. |
| [`src/scripting/`](src/scripting/) | Lua startup, manifest execution, and server native bindings. |
| [`resources/`](resources/) | Sample resource directory referenced by the default configuration. |

The server discovers resources, runs configured scripts, and prepares the status
responses at startup.
HTTP requests reuse the serialized responses.

## Development checks

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo test --release --locked
```

The tests cover configuration validation, relative resource paths, discovery
through category folders, duplicate resource names, manifest script ordering,
Lua path validation, startup instruction limits, resource state during startup,
resource enumeration shared across Lua VMs, and startup console variable reads.

## License

[Apache License 2.0](LICENSE).
