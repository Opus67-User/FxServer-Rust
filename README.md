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
is running. The bundled sample resource appears as `example` under
`discoveredResources`. Press Ctrl+C to stop the server.

To select a different configuration, pass its path after Cargo's argument
separator. Add `--release` for an optimized build.

```sh
cargo run --locked --release -- path/to/server.toml
```

## Configuration

The server reads [`server.toml`](server.toml) at startup. Omitted settings use the
defaults below. Unknown top-level keys, blank server labels, and a zero player limit cause
startup to fail with an error.

| Setting | Default | Purpose |
| --- | --- | --- |
| `bind` | `127.0.0.1:30120` | IP address and TCP port for the HTTP listener. Use port `0` to let the operating system choose a free port. |
| `hostname` | `FxServer-Rust` | Server name in the status response. |
| `gametype` | `Freeroam` | Game mode label in the status response. |
| `mapname` | `San Andreas` | Map label in the status response. |
| `max_clients` | `32` | Player capacity advertised by the status endpoints. |
| `resources_dir` | `resources` | Existing directory containing resource folders. Relative paths are resolved from the config file's directory. |
| `start_resources` | `[]` | Names of local resources to start in the order listed. |
| `convars` | `{}` | Startup variables exposed to resource scripts as string values. |

Resource discovery looks for `fxmanifest.lua` or the legacy `__resource.lua` in
resource folders directly below the root or inside bracketed category folders
such as `[local]`. The server lists resource names in sorted order and reports
both paths if a name occurs twice. Discovery uses file metadata. [Cfx.re resource manifest reference](https://docs.fivem.net/docs/scripting-reference/resource-manifest/resource-manifest/).

## Lua resource startup

Set `start_resources` in [`server.toml`](server.toml) to enable the bundled
example.

```toml
start_resources = ["example"]
```

Run `cargo run --locked` again. The example logs its name and state using
`GetCurrentResourceName()` and `GetResourceState()` from its startup script. After successful startup, `GET /info.json` includes
`example` in the `resources` array.

The runtime reads the chosen manifest in a separate Lua VM. It runs
`server_script`, `server_scripts`, `shared_script`, and `shared_scripts`
entries in declaration order. Use explicit paths to Lua source files within the
resource directory. Each VM has a 16 MiB memory limit and a one-million-instruction
budget. Each Lua source file may be up to 1 MiB, with up to 128 script declarations
per manifest. Tables can use metatables with regular metamethods. Garbage-collection
finalizers are disabled to keep Lua callbacks within the instruction budget. The
runtime executes top-level code at startup. Timers, events,
and additional script runtimes are future milestones.

### Resource natives

| Native | Result |
| --- | --- |
| `GetCurrentResourceName()` | Name of the resource that owns the running script. |
| `GetResourceState(name)` | `starting` while the named resource runs its startup scripts, `started` after successful startup, `stopped` for a discovered resource that has yet to start, or `missing` for an unknown name. |
| `GetNumResources()` | Count of all discovered resources, including stopped resources. Refreshes the enumeration snapshot shared by resource Lua VMs. |
| `GetResourceByFindIndex(index)` | Name at a zero-based index in that snapshot. Returns `nil` before the first refresh or when the index is out of range. |

FxServer-Rust enumerates its startup catalog by resource name. FXServer build
38781 enumerates its live resource registry in container iteration order. Live comparison found
different counts in the default setup and different ordering with the same
registry names. [Live comparison results](docs/native-compatibility.md#live-comparison-on-windows)
[Cfx.re resource native handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/ResourceScriptFunctions.cpp) · [Cfx.re resource manager](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/ResourceManager.cpp)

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
| `GetConvarBool(name, default)` | Lua `false` for zero and the integer `1` for a nonzero parsed value or true default, following the reference Lua return convention. |

The implementation covers named Lua getters on the startup table. All
console variable scenarios in the live probe matched the stock executable.
Interactive console changes, listeners, and per-resource access controls
remain pending.
[Cfx.re console native handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/ConsoleScriptFunctions.cpp) · [Cfx.re Lua return conversion](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/include/ScriptInvoker.h)

### Server runtime natives

| Native | Lua result on FXServer |
| --- | --- |
| `IsDuplicityVersion()` | Integer `1`, which is truthy in Lua. |
| `GetGameName()` | String `"fxserver"`. |
| `GetHashKey(model)` | Signed 32-bit Jenkins one-at-a-time hash of the model name, with ASCII case folding and C-string termination. |

The Lua test expectations are derived from the generated wrappers in Windows
FXServer artifact 38781 and the corresponding Cfx.re source. The tests cover
server return types, input coercion, null argument errors, signed hash results,
and non-ASCII bytes. All runtime identity and hash scenarios in the live
probe matched the stock executable.
[FXServer artifact](https://runtime.fivem.net/artifacts/fivem/build_server_windows/master/38781-8cbec36a01aedf659430869cddaee6ac1c949d08/server.7z) · [Cfx.re source revision](https://github.com/citizenfx/fivem/tree/8cbec36a01aedf659430869cddaee6ac1c949d08)

### Native parity probe

The [native parity probe](tests/fixtures/native_parity/) exercises server
identity, hashing, resource enumeration, and console variable reads.

```sh
cargo run --locked -- tests/native-parity.toml
```

For the same probe on stock FXServer build 38781, place `native_parity` in its
resources directory alongside the `native_parity_stopped` fixture. Run the
following server commands in order.

```text
set fxserver_rust_parity_value "-17suffix"
set parity_decimal "  -12.5suffix"
set parity_hex "0x1.8p+2suffix"
set parity_underflow "1e-60"
set parity_subnormal "1e-44"
set parity_overflow "1e80"
set parity_nan "NaN(payload)"
set parity_infinity "-Infinitytail"
ensure native_parity
```

Capture each server's console output as a separate UTF-8 log. Use the same
resource registry on both servers for the raw resource count and index-zero
lookups. The probe logs the Lua type and value of each scenario. It encodes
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
| `GET /info.json` | Server version, advertised capacity, and discovered resource names. The `resources` array lists successfully started resources. |
| `GET /dynamic.json` | Server name, game mode, map label, advertised capacity, and player count. The prototype reports zero connected players. |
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

A separate live run matched all 16 edge-probe results against FXServer,
including conversion side effects, signed hashes, embedded NUL bytes and
case-sensitive resource names. The existing 23-case probe still showed
its known default resource-count difference. [Compatibility status](docs/native-compatibility.md)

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

The same runner compared the release build from `2f8d00b` with FXServer
38781. A separate run measured the Rust baseline `8b5860a` against the same
stock build with the same launch order. Both runs completed on the Windows
host above. Together they measured **57,344
HTTP requests** and **2.7 million Lua native calls**. All workload checksums
agreed. Each Lua median uses nine batches of 25,000 operations. Each HTTP row
uses seven trials per server and connection mode.

| Lua workload | FXServer (ms) | Rust baseline (ms) | Rust branch (ms) |
| --- | ---: | ---: | ---: |
| Integer arithmetic and modulo | 0.180 | 0.301 | 0.291 |
| `GetHashKey()` with repeated model names | 2.897 | 2.603 | 2.535 |
| `GetConvarInt()` with a decimal prefix | 10.468 | 6.952 | 6.540 |
| `GetResourceState()` for the calling resource | 4.083 | 2.703 | 2.620 |

| Connection mode | Workers | FXServer req/s | Rust baseline req/s | Rust branch req/s | FXServer / Rust branch p95 (ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Keep-alive requested | 1 | 621 | 7,273 | 12,520 | 14.441 / 0.097 |
| Keep-alive requested | 8 | 9,108 | 12,939 | 12,517 | 1.676 / 0.915 |
| Keep-alive requested | 32 | 7,485 | 8,466 | 11,616 | 9.623 / 5.769 |
| New TCP per request | 1 | 101 | 114 | 97 | 16.079 / 16.139 |
| New TCP per request | 8 | 3,493 | 3,617 | 5,903 | 2.123 / 2.080 |
| New TCP per request | 32 | 5,665 | 4,502 | 5,898 | 8.702 / 8.287 |

Stock columns use the run paired with the branch. The branch beat FXServer
in all three timed native workloads. FXServer remained faster in the
arithmetic batch and in one-worker throughput when every request opened a
new TCP connection. HTTP medians varied between campaigns. These
measurements concern the existing benchmark workloads and do not establish
the speed of the new natives or of a live client session.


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
```

The tests cover configuration validation, relative resource paths, discovery
through category folders, duplicate resource names, manifest script ordering,
Lua path validation, startup instruction limits, resource state during startup,
resource enumeration shared across Lua VMs, and startup console variable reads.

## License

[Apache License 2.0](LICENSE).
