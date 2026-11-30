# FxServer-Rust

A Rust server prototype that discovers FiveM resources, runs Lua server scripts
at startup, and serves HTTP status. FiveM client connections and game
synchronization are tracked in the [roadmap](TODO.md).

## Quick start

Install stable Rust and a C toolchain, then run from the repository root.

```sh
cargo run --locked
```

Check [/info.json](http://127.0.0.1:30120/info.json) and stop the server with
Ctrl+C. To use a different configuration, pass its path to the server.

```sh
cargo run --release --locked -- path/to/server.toml
```

## Configuration

Edit [server.toml](server.toml) to start the bundled example. Relative resource
paths are resolved from the configuration file's directory.

```toml
bind = "127.0.0.1:30120"
resources_dir = "resources"
start_resources = ["example"]

[convars]
feature_enabled = "true"
```

Use `fxmanifest.lua` or `__resource.lua` inside a resource directory. Shared
scripts run before server scripts. Script declarations accept local paths
and globs such as `scripts/**/*.lua`.

## Lua startup and HTTP status

Startup natives cover resource queries and files, runtime identity, hashing,
convars and status setters, password hashing, and resource KVP. Lua can also
call supported startup getters through `Citizen.InvokeNative`. See the
[checked bindings](TODO.md#native-by-native-checklist) and [FXServer 38781
comparisons](docs/native-compatibility.md).

| Route | Response |
| --- | --- |
| `/healthz` | HTTP service status |
| `/info.json` | Build, advertised variables, and started resources |
| `/dynamic.json` | Server name, game mode, map, and advertised capacity |
| `/players.json` | Empty player list in the startup prototype |

## Performance benchmark

Historical Windows release measurements against **FXServer 38781**. The Rust
revision is the integrated `native/parity-roadmap` build measured after
`999ebe2`.

| Lua median per 25,000 calls | FXServer | Rust |
| --- | ---: | ---: |
| `GetHashKey()`, repeated names | 2.867 ms | 2.531 ms |
| `GetConvarInt()`, decimal prefix | 10.116 ms | 7.777 ms |
| `GetResourceState()`, own resource | 3.917 ms | 2.616 ms |

With eight keep-alive workers, Rust reached **14,534 req/s** versus
**10,767 req/s** for FXServer on `/dynamic.json`. With a new TCP connection
per request at eight workers, FXServer reached **4,547 req/s** versus
**4,316 req/s** for Rust. The [full benchmark record](docs/benchmarks.md)
includes latency, trial counts, host details, checksums, and earlier runs.

Set `CFX_BENCH_LICENSE_KEY` in the process environment and run the Windows
benchmark. Repeat with `--reverse-order`.

```powershell
cargo build --release --locked
python -B tools/server_benchmark.py --stock C:\path\to\FXServer.exe --rust .\target\release\fxserver-rust.exe --output benchmark.json
```

## Development

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo test --release --locked
```

### Native parity probe

```sh
cargo run --locked -- tests/native-parity.toml
```

[Reproduce the comparison with stock FXServer](docs/native-compatibility.md#reproduce-the-native-parity-probe).
[Agent workflow](AGENTS.md) · [Active work](WORKING.md) · [Apache License 2.0](LICENSE)
