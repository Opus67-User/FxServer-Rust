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

Windows release measurements against **FXServer 38781** on November 30,
2026, using Rust revision `19cd2b629`. The Lua results are medians over 18
measured batches per runtime across both server launch orders.

| Lua workload | Previous Rust | FXServer | Updated Rust |
| --- | ---: | ---: | ---: |
| `GetConvarInt` by hash, implicit result, 2,000 calls | 3.093 ms | 0.714 ms | 0.421 ms |
| Same hash with `ResultAsInteger()`, 2,000 calls | 0.437 ms | 0.721 ms | 0.414 ms |
| Eight mixed natives by name, 4,000 calls | 0.987 ms | 1.094 ms | 1.002 ms |
| Eight mixed natives by hash with markers, 4,000 calls | 0.766 ms | 0.772 ms | 0.773 ms |
| Typed KVP reads, 15,000 calls | 4.217 ms | 12.199 ms | 4.439 ms |
| KVP no-sync write, read and delete, 2,000 iterations | 59.024 ms | 17.381 ms | 63.015 ms |
| Repeated KVP prefix scans, 300 scans of 32 keys | 2.537 ms | 3.080 ms | 2.824 ms |
| Mixed Lua arithmetic, 25,000 iterations | 2.053 ms | 1.278 ms | 2.211 ms |

Markerless integer dispatch took **41% less time than FXServer** and 86%
less time than the previous Rust version. Every measured dispatch batch
returned the expected checksum of 48,000. The mixed marked workload was
within 0.001 ms of stock. With eight keep-alive workers on `/dynamic.json`,
Rust reached 14,188 req/s with 1.019 ms p95 latency, and FXServer reached
9,439 req/s with 1.728 ms p95 latency. [All 13 workloads, HTTP results and measurement limits](docs/benchmarks.md#markerless-citizeninvokenative)

Set `CFX_BENCH_LICENSE_KEY` in the process environment and run the Windows
benchmark. Repeat each command with `--reverse-order` and a new output filename.

```powershell
cargo build --release --locked
python -B tools/server_benchmark.py --stock C:\path\to\FXServer.exe --rust .\target\release\fxserver-rust.exe --output benchmark.json
python -B tools/server_benchmark.py --stock C:\path\to\FXServer.exe --rust .\target\release\fxserver-rust.exe --dispatch-only --output dispatch.json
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
