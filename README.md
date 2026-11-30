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
resources directory and run the following server commands in order.

```text
set fxserver_rust_parity_value "-17suffix"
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

On the measured Windows host, the Rust server handled the status endpoint
faster with keep-alive requested. The result was mixed when each request
opened a new TCP connection. Rust was faster in the `GetConvarInt()` batch.
FXServer was faster in the arithmetic, `GetHashKey()`, and
`GetResourceState()` batches.

The reference was the official **FXServer Windows build 38781**. The Rust
binary was built from commit `5c92458` with `cargo build --release --locked`
using rustc 1.100.1. Both ran on the same Intel Core i7-13700H host
(14 cores, 20 logical processors) with Windows 11 Pro build 26300 and a
Python 3.12.10 client on loopback. Two campaigns reversed server launch
order. HTTP trials alternated which server went first.

### HTTP status

The client made **57,344 measured GET requests** to `/dynamic.json`.
All returned HTTP 200. Each row uses 14 trials per server after warm-up.
The table shows the median throughput and the medians of per-trial p50
and p95 latencies. The responses contained the same checked status fields.
The payload was 126–127 bytes on FXServer and 109 bytes on Rust.

| Connection mode | Workers | FXServer req/s | Rust req/s | FXServer p50 / p95 (ms) | Rust p50 / p95 (ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Keep-alive requested | 1 | 613 | 5,250 | 0.200 / 14.119 | 0.104 / 0.273 |
| Keep-alive requested | 8 | 7,153 | 8,415 | 0.845 / 2.412 | 0.761 / 1.918 |
| Keep-alive requested | 32 | 6,536 | 7,487 | 3.581 / 10.611 | 3.100 / 9.035 |
| New TCP per request | 1 | 113 | 107 | 13.466 / 16.045 | 14.092 / 16.073 |
| New TCP per request | 8 | 3,422 | 3,184 | 1.929 / 3.010 | 1.888 / 2.896 |
| New TCP per request | 32 | 3,724 | 3,753 | 7.849 / 13.112 | 7.582 / 12.914 |

The largest throughput difference was **8.57×** with one worker requesting
keep-alive. In the median one-worker trial, FXServer marked 32 of 192
responses to close the connection and Rust marked zero. With 8 and 32
workers and keep-alive requested, Rust delivered 18% and 15% more requests
per second. With 32 workers opening a new connection on every request, the
median throughputs were within 1% and the lead changed between campaigns.

### Lua startup workload

Each workload ran **18 measured batches per server** after warm-up, with
25,000 operations per batch and **3.6 million timed operations** across
both servers. The checksums matched for every workload. Times are medians
of wall-clock intervals between console markers observed by the harness.
Console delivery and host scheduling affect these intervals, especially
for the sub-millisecond arithmetic batch. The Rust runtime kept its
regular instruction limit active.

| Workload | FXServer (ms) | Rust (ms) | Lower median |
| --- | ---: | ---: | --- |
| Integer arithmetic and modulo | 0.197 | 0.296 | FXServer |
| `GetHashKey()` | 2.974 | 4.997 | FXServer |
| `GetConvarInt()` with a decimal prefix | 11.156 | 7.114 | Rust |
| `GetResourceState()` for the current resource | 4.192 | 5.688 | FXServer |

These measurements cover the HTTP status endpoint and Lua startup workloads.
Player connections, gameplay, entity synchronization, and OneSync are outside
the measured scope.

### Reproduce on Windows

Build the Rust binary and set `CFX_BENCH_LICENSE_KEY` in the process environment
to an FXServer registration key. Pass the original build's executable to the
benchmark runner.

```powershell
cargo build --release --locked
python -B tools/server_benchmark.py --stock C:\path\to\FXServer.exe --output benchmark.json
python -B tools/server_benchmark.py --stock C:\path\to\FXServer.exe --output benchmark-reverse.json --reverse-order
```

The runner creates temporary loopback servers and identical Lua workloads.
The JSON files contain each measured sample.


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
