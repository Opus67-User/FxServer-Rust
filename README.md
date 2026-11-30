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

The previous Rust build (`18761fb22`) and the journal-flush build (`8ca2e8350`) ran on the same Windows host against FXServer 38781. Each median pools nine measured batches per launch order after warm-up.

| Lua workload | Previous Rust (ms) | FXServer (ms) | Updated Rust (ms) |
| --- | ---: | ---: | ---: |
| Write and read 2,000 retained integer keys, including flush | 13.935 | 9.706 | 7.421 |
| Write, read, delete and verify, including flush | 11.121 | 18.241 | 11.704 |
| Write, read, delete and verify | 9.600 | 16.378 | 9.527 |
| Typed KVP reads | 4.632 | 10.597 | 4.229 |
| Repeated KVP prefix scans | 2.639 | 2.905 | 2.556 |
| Markerless integer convar by hash | 0.442 | 0.698 | 0.421 |
| Eight mixed natives by hash | 0.767 | 0.763 | 0.759 |

Rust took **24% less time than FXServer** to write, read and flush 2,000 retained keys. Rust led in both launch orders. The mutation-and-delete case with flush was 5% slower than the previous Rust build. After forced process termination, both servers recovered all 2,000 values. [Full Lua and HTTP timings](docs/benchmarks.md#flush-with-2000-retained-keys) · [Recovery probe](docs/native-compatibility.md#resource-key-value-storage)

Set `CFX_BENCH_LICENSE_KEY` in the process environment and run the Windows
benchmark. Repeat each command with `--reverse-order` and a new output filename.

```powershell
cargo build --release --locked
python -B tools/server_benchmark.py --stock C:\path\to\FXServer.exe --rust .\target\release\fxserver-rust.exe --output benchmark.json
python -B tools/server_benchmark.py --stock C:\path\to\FXServer.exe --rust .\target\release\fxserver-rust.exe --kvp-flush --output kvp-flush.json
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
