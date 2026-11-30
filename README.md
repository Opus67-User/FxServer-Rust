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

Windows release measurements against FXServer 38781 on November 30, 2026.
Each Lua timing is the median of 18 measured batches across both server
launch orders. The previous Rust release was measured again on the same host.

| Lua workload | Previous Rust | FXServer | Updated Rust (`c09087dbe`) |
| --- | ---: | ---: | ---: |
| KVP no-sync write, read, delete and verify, 2,000 iterations | 67.177 ms | 16.301 ms | **9.683 ms** |
| Same workload including a final flush | 56.845 ms | 17.583 ms | **10.842 ms** |
| Write and read 2,000 distinct retained keys, including flush | 39.090 ms | **9.378 ms** | 13.282 ms |
| Typed KVP reads, 15,000 calls | 4.375 ms | 9.690 ms | 4.346 ms |
| Repeated KVP prefix scans, 300 scans of 32 keys | 2.738 ms | 3.089 ms | 2.696 ms |
| Markerless `GetConvarInt` by hash, 2,000 calls | 0.414 ms | 0.726 ms | 0.437 ms |
| Eight mixed natives by hash with markers, 4,000 calls | 0.764 ms | 0.796 ms | 0.770 ms |

Rust took **41% less time than stock** in the original KVP mutation loop
and led in both launch orders. In separate 2,000-key tests, no-sync
insertion took 4.339 ms on Rust versus 5.519 ms on stock. Deletion took
3.753 ms versus 5.970 ms. Stock retained the lead when all 2,000 new keys
had to be flushed. With eight keep-alive workers on `/dynamic.json`, Rust
served 14,362 req/s at 0.991 ms p95 and FXServer served 7,808 req/s at
1.734 ms p95. [All workloads and timings](docs/benchmarks.md#no-sync-kvp-writes-and-deletes) · [Process recovery results](docs/native-compatibility.md#resource-key-value-storage)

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
