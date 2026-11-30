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

Windows FXServer 38781 and Rust release `e18a98feb` ran on the same host. The previous Rust runtime was `32dfaf9bd`. Lua timings are medians of 18 measured startup batches per runtime. HTTP rates are medians of 14 trials per condition. Both launch orders are represented.

| Target workload | Previous Rust | FXServer | Updated Rust | Rust speed relative to stock |
| --- | ---: | ---: | ---: | ---: |
| Lua integer arithmetic | 0.234 ms | 0.262 ms | 0.241 ms | 1.09× |
| Mixed Lua arithmetic | 2.133 ms | 1.681 ms | 2.026 ms | 0.83× |
| Three cost-11 bcrypt verifications | 345.817 ms | 338.626 ms | 335.387 ms | 1.01× |
| New TCP, one worker | 102 req/s | 102 req/s | 105 req/s | 1.03× |
| New TCP, 32 workers | 3,710 req/s | 2,782 req/s | 2,911 req/s | 1.05× |

0 of the five workloads reached 1.5× in both launch orders. Ratios use unrounded medians. Each benchmark uses the original instruction budget, bcrypt cost and HTTP connection policy. [All Lua workloads, HTTP latency and pilot results](docs/benchmarks.md#five-remaining-performance-targets)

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
