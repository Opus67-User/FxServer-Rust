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

Windows release measurements compare Rust runtime `633a8e291` with stock FXServer 38781. Each Lua median pools 18 measured batches across both launch orders. HTTP throughput is the median of 14 trials per condition.

| Target workload | FXServer | Rust | Rust speed relative to stock |
| --- | ---: | ---: | ---: |
| Repeated model hash | 4.260 ms | 1.860 ms | 2.29× |
| 2,000 distinct missing KVP reads, historical fixture | 1.055 ms | 0.518 ms | 2.04× |
| Integer Lua arithmetic | 0.328 ms | 0.275 ms | 1.19× |
| Mixed Lua arithmetic | 1.912 ms | 2.122 ms | 0.90× |
| Three bcrypt verifications at cost 11 | 344.692 ms | 368.543 ms | 0.94× |
| New TCP, one worker | 97 req/s | 96 req/s | 0.98× |
| New TCP, 32 workers | 3,445 req/s | 3,655 req/s | 1.06× |

Two of the seven target workloads exceeded 1.5× in both launch orders. A separate populated-store miss test measured 1.560 ms on stock and 0.395 ms on Rust. At 32 new-TCP workers, p95 latency was 14.052 ms on stock and 14.023 ms on Rust. [All workloads, parity checks and pilot results](docs/benchmarks.md#seven-performance-targets)

Set `CFX_BENCH_LICENSE_KEY` in the process environment and run the Windows
benchmark. Repeat each command with `--reverse-order` and a new output filename.

```powershell
cargo build --release --locked
python -B tools/server_benchmark.py --stock C:\path\to\FXServer.exe --rust .\target\release\fxserver-rust.exe --output benchmark.json
python -B tools/server_benchmark.py --stock C:\path\to\FXServer.exe --rust .\target\release\fxserver-rust.exe --kvp-flush --output kvp-flush.json
python -B tools/server_benchmark.py --stock C:\path\to\FXServer.exe --rust .\target\release\fxserver-rust.exe --kvp-misses --output kvp-misses.json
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
