# FxServer-Rust

A Rust server prototype that discovers FiveM resources, runs Lua server scripts
at startup, and serves HTTP status. FiveM client connections and game
synchronization are tracked in the [roadmap](TODO.md).

## Quick start

### Play locally from FiveM on Windows

The local multiplayer launcher runs official FXServer with the Cfx.re
Freeroam resources. The Rust executable provides the separate Lua startup
and HTTP status prototype.

Extract the official FXServer artifact under
`%LOCALAPPDATA%\FxServer-Rust\fxserver-38781` and clone the stock resources.
The launcher also accepts explicit paths with `-Executable` and
`-DataDirectory`. [Official FXServer setup](https://docs.fivem.net/docs/server-manual/setting-up-a-server-vanilla/) · [Windows build 38781](https://runtime.fivem.net/artifacts/fivem/build_server_windows/master/38781-8cbec36a01aedf659430869cddaee6ac1c949d08/server.7z)

```powershell
git clone https://github.com/citizenfx/cfx-server-data.git "$env:LOCALAPPDATA\FxServer-Rust\server-data"
pwsh -NoProfile -File .\tools\start-fivem.ps1
```

Enter the Cfx.re server license key at the masked prompt, or supply
`CFX_SERVER_LICENSE_KEY` in the process environment. The launcher writes
its configuration in the external data directory and removes it when the
process exits. Open the FiveM F8 console on the same PC and enter
`connect 127.0.0.1:30120`. Both TCP and UDP bind to loopback. Press Ctrl+C
in the server terminal to stop it. [FiveM Direct Connect](https://docs.fivem.net/docs/support/server-issues/#direct-connect-test)

### Run the Rust prototype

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

Windows release measurements on December 1, 2026 compare stock FXServer 38781 with Rust runtime `b56b1f67f`. The prior Rust runtime was `30d5c33e9`. Lua medians pool 18 measured batches, and HTTP throughput medians pool 14 trials. The table also gives the speed ratio in each launch order.

| Workload | Previous Rust | FXServer | Updated Rust | Pooled ratio | Stock first / Rust first |
| --- | ---: | ---: | ---: | ---: | ---: |
| Mixed Lua arithmetic | 1.203 ms | 2.390 ms | 1.151 ms | 2.08x | 2.21x / 1.96x |
| Three cost-11 bcrypt verifications | 285.896 ms | 301.349 ms | 326.985 ms | 0.92x | 0.96x / 0.92x |
| Fresh TCP, one worker | 83 req/s | 103 req/s | 96 req/s | 0.93x | 0.91x / 0.85x |
| Fresh TCP, 32 workers | 6,260 req/s | 4,090 req/s | 4,379 req/s | 1.07x | 1.01x / 0.95x |

1 of these four targets reached a 1.5x lead in both launch orders. Ratios divide stock time by Rust time for Lua and Rust throughput by stock throughput for HTTP. [Full results, Lua and TCP diagnostics](docs/benchmarks.md#mixed-numeric-lua-prototype-and-transport-measurements)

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
