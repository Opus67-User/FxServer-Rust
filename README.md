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

Windows release measurements compare the previous Rust build (`49d75df1c`), the optimized build (`130620722`) and stock FXServer 38781. Each Lua median pools nine measured batches per launch order after warm-up.

| Lua workload | Previous Rust (ms) | FXServer (ms) | Updated Rust (ms) |
| --- | ---: | ---: | ---: |
| Write, read, delete and verify, including flush | 11.643 | 17.870 | 10.640 |
| Write and read 2,000 retained integer keys, including flush | 7.362 | 9.512 | 6.515 |
| Write, read, delete and verify | 9.714 | 15.231 | 8.715 |
| Typed KVP reads | 4.424 | 8.959 | 4.268 |
| Repeated KVP prefix scans | 2.562 | 2.954 | 2.494 |
| Markerless integer convar by hash | 0.422 | 0.693 | 0.424 |
| Eight mixed natives by hash | 0.764 | 0.809 | 0.756 |

The write/delete loop including flush improved by **8.6%** from the freshly measured Rust baseline. Stock-first Rust medians fell from 11.635 to 10.855 ms and Rust-first medians fell from 11.651 to 10.607 ms. The 2,000 retained keys also flushed faster in both launch orders. Every flush batch yielded 2,001,000. [Full native and HTTP timings](docs/benchmarks.md#kvp-mutation-reads-and-flush)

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
