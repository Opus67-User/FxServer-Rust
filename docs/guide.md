# FxServer-Rust guide

A Rust server prototype that discovers FiveM resources, runs Lua server scripts
at startup, serves status, and supports a playable local FiveM session.

## Quick start

### Set up a local FiveM server on Windows

Install stable Rust with Cargo, the Visual Studio C++ build tools and the
Windows SDK. From the repository root, double-click [setup.cmd](../setup.cmd)
or run it in PowerShell.

```powershell
.\setup.cmd
```

The first run builds the release executable, downloads the pinned
[CitizenFX base resources](https://github.com/citizenfx/cfx-server-data/tree/bb4991a608977650e59c647961dcf39d7ea98599)
and [OneSync dictionary](onesync-wire.md#client-dictionary), checks
both SHA-256 digests and starts the server. Subsequent launches can use
`server-data\run.cmd` directly. This folder can run independently of Cargo.
Run `setup.cmd` again after updating the source. It replaces the executable
and adds missing starter files while preserving existing configurations
and resource edits.

- Enter `connect 127.0.0.1:30120` in the FiveM F8 console. This preset targets
  local GTA V Legacy build 3889 with OneSync and 32 slots.
- Check [server info](http://127.0.0.1:30120/info.json) and
  [current map](http://127.0.0.1:30120/dynamic.json). The starter game mode
  is Freeroam on `fivem-map-hipster`.
- Edit `server-data\server.cfg` for the hostname, endpoints, slot limit and
  resource order. Put custom resources in `server-data\resources\[local]`,
  then add `ensure NAME` to the CFG. Use `refresh`, `ensure NAME` and
  `restart NAME` in the console, or `quit` to shut down.
- The [TOML preset](../tools/server-data/server.toml) sets
  `local_builtin_resources = false` so the supplied `spawnmanager` and
  `basic-gamemode` own player spawning. Other presets keep the built-ins.
- For [system chat on a fresh install](base-resources.md), pass
  `-SystemResourcesDir "C:\FXServer\citizen\system_resources"` to
  `tools/setup-server.ps1`. For an existing folder, set
  `system_resources_dir` in the TOML to the
  absolute path of an FXServer installation's `citizen/system_resources`
  directory. Change `resources_useSystemChat` to `1` in the CFG and add
  `ensure chat`.

To prepare a separate folder without starting it and check the unmodified
installation on a temporary loopback port, run

```powershell
powershell.exe -NoProfile -File .\tools\setup-server.ps1 -Destination .\server-data
python -B .\tools\check_server_setup.py .\server-data
```

The generated `server-data` directory is ignored by Git. Back it up before
moving the server. Local game sessions require loopback endpoints. Public
registration, signed player admission, txAdmin and full script host support
remain [open](../TODO.md).

### Run the lightweight local preset on Windows

```powershell
pwsh -NoProfile -File .\tools\start-fivem.ps1
```

The launcher builds and starts the Rust server using `server.local-game.toml`.
In FiveM, select **Connect to localhost on LAN**, or enter
`connect 127.0.0.1:30120` in the F8 console. The bundled client resource spawns
the player at Legion Square after the game loads.

Local game mode binds TCP and UDP to loopback. The launcher reserves two
slots and selects the GTA V Legacy 3258 executable for the tested peer-hosted
multiplayer path. On the same machine, launch a second FiveM instance with
`-cl2 -b3258`. Connect both clients to the same loopback address. Public
admission, broader OneSync support, and general resource packaging remain on the
[roadmap](../TODO.md). Pass a different TOML file with `-Config`. See the
[live client test](local-fivem-session.md) for reproduction and results.

For the local GTA V Legacy 3889 multiplayer test, use the separate
[local OneSync configuration](local-onesync.md). It requires the
reference clone dictionary as a local file. It supports local clothing and
vehicle asset downloads and up to 55 fixed-slot loopback sessions.
The opt-in [virtual slot mode](onesync-wire.md#local-virtual-player-slots)
has separate tests for 1,000 loopback ENet connections and simulated
player replication. [Two live 3889 clients](onesync-wire.md#live-rust-virtual-slot-check)
verified virtual slots, bucket isolation and reentry. Live gameplay at
1,000 players remains unverified.
OneSync defaults to NAK recovery. Enable [positive acknowledgments](onesync-wire.md#local-arq-recovery) with `onesync_automaticResend`.
Two live 3889 clients verified vehicle control handoff and mounted cannon
damage with 200 ms nominal round-trip delay and 1% configured UDP loss.
See the [driving probe and results](local-onesync.md#vehicle-control-and-weapons-under-delay).
The [Lua gameplay probe](onesync-lua-gameplay.md) verifies client/server events,
vehicle creation, routing buckets and server-written state bags with two clients.
See [event limits and delivery](latent-resource-events.md#event-limits-and-lua-delivery) for rate settings, pending transfers and local burst results.

The Windows starter enables [local Mumble voice](local-mumble-voice.md)
on the game port, with encrypted UDP and a TLS fallback. For other local
presets set `local_game = true` and `local_voice = true`. Two GTA V Legacy
3889 clients negotiated UDP. The [Opus check](mumble-audio-test.md)
decoded test tones in both directions over each transport.

### Run with Cargo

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

Edit [server.toml](../server.toml) to start the bundled example. Relative resource
paths are resolved from the configuration file's directory.

```toml
bind = "127.0.0.1:30120"
resources_dir = "resources"
start_resources = ["example"]

[convars]
feature_enabled = "true"
```

Use `system_resources_dir` to point to an existing FXServer installation's
`citizen/system_resources` directory. When omitted, the server looks for
`citizen/system_resources` alongside the configured resource directory.
The stock files come from the FXServer installation. Use `ensure chat` to start
its Lua chat resource. `monitor`, `yarn`, and `webpack` require the JavaScript
server runtime. See the [system resource policy and checks](native-compatibility.md#bundled-system-resources).

Trusted JavaScript and classic C# server scripts require explicit host
configuration. See [Node setup](node-runtime.md) and
[Windows managed setup](mono-runtime.md). The managed host runs
a pinned classic assembly with Tick and Delay support. The Node host
supports selected commands, events, exports, installed CommonJS packages
and [Node version selection](node-runtime.md#node-version-selection).
For QBCore and ESX see the [character checks](runtime-verification.md#package-and-character-checks-on-2026-12-12).
See the [runtime comparisons](runtime-verification.md#resource-runtime-comparisons-on-2026-12-12). The optional [local MySQL profile](local-mysql.md)
uses a pinned OxMySQL 2.14.4 bundle, `local_oxmysql = true` and a private
`FXSERVER_OXMYSQL_URL` environment variable. See the [framework
checks](runtime-verification.md#integrated-runtime-follow-up)
for dependency versions and the per-resource JSON setting.

The watchdog warns on stalled script and game transport work after 45 seconds
and exits the server with code `70` after 300 seconds. Set `warn_after_ms` and
`shutdown_after_ms` in the `[watchdog]` TOML table to tune the thresholds. A
shutdown timeout of `0` keeps warnings and disables watchdog termination.
[Watchdog behavior and verification](native-compatibility.md#server-loop-watchdog)

With `server.cfg` and `resources` in the repository root, let Cargo start
the server with the FXServer-style configuration.

```powershell
cargo run --locked -- +exec server.cfg +set resources_useSystemChat 0
```

An optional TOML path before the startup commands supplies the listener
and resource settings. For a separate server folder, run the built
executable from that folder. Nested `exec` paths resolve from the working
directory. See the [startup command results and scope](native-compatibility.md#startup-cfg-command-processing).

Use `endpoint_add_tcp` and `endpoint_add_udp` in a CFG file, or set
`tcp_endpoints` and `udp_endpoints` in TOML to arrays of socket addresses.
The `bind` setting supplies one TCP and one UDP listener when no endpoints
are specified. Local game sessions require a loopback listener for each
protocol.

Use `fxmanifest.lua` or `__resource.lua` inside a resource directory. Shared
scripts run before server scripts. Script declarations accept local paths
and globs such as `scripts/**/*.lua`. An explicit reference such as
`@other_resource/scripts/init.lua` loads a script into the declaring resource's VM.

## Resource lifecycle

Enter `refresh`, `start NAME`, `ensure NAME`, `stop NAME`, or `restart NAME`
on the server's standard input. Pass a bracketed category such as `[local]`
to `start`, `ensure`, or `stop` to operate on its resources. `ensure` restarts
a running resource once initial configuration finishes. Resource scripts can
schedule Lua threads and timers and yield in local event handlers and exports.
See the [lifecycle behavior and verification](native-compatibility.md#live-resource-lifecycle-and-script-hosting).

## Server administration

The standard input console accepts resource-owned commands and
`quit "reason"`. Use `add_ace`, `remove_ace`, `add_principal`, and
`remove_principal` to manage permissions at startup or while the server is
running. A resource executes commands as `resource.<name>`. Admitted local
players use their `player.<id>` and `identifier.ip:<address>` principals.
See the [administration comparison](native-compatibility.md#server-configuration-and-administration).

## Lua startup and HTTP status

Startup natives cover resource queries and files, runtime identity, hashing,
convars and change listeners, status setters, password hashing, resource KVP,
collision shape geometry, the live player roster, local events, and resource exports. Lua
scripts can call supported natives through `Citizen.InvokeNative`. See the
[checked bindings](../DONE.md#native-by-native-checklist) and [FXServer 38781
comparisons](native-compatibility.md).

| Route | Response |
| --- | --- |
| `/healthz` | HTTP service status |
| `/info.json` | Build, advertised variables, and started resources |
| `/dynamic.json` | Server name, game mode, map, and advertised capacity |
| `/players.json` | Anonymized connected-player records by default. A matching `X-Players-Token` header or `token` query parameter reveals player IDs, names, identifiers, and ping. |
| `POST /client` | Initial request validation and admission status |

Set `sv_playersToken` with `set` in a private CFG file or under `[convars]`
in TOML to enable the detailed roster. The two-client PowerShell probe uses
`FXSERVER_PLAYERS_TOKEN` to check the exact player IDs when a token is configured.

## Performance benchmark

### General Lua native dispatch

On December 12, 2026, six general `Citizen.InvokeNative` workloads
took 15.9–22.2% less time than on dev at `0f2a734` across 12 paired
Windows release launches. The median for 2,000 metadata calls fell
from 10.708 to 8.347 ms. All six probe checksums and all 13 standard
Lua checksums matched. The mixed hash median rose 4.4% in the full
suite and fell 4.4% in a shorter control. With eight persistent HTTP
connections throughput moved from 6,888 to 6,893 requests/s and
p95 from 2.200 to 2.222 ms. The active timer cycle median rose 0.8%.
The initial 3.1% increase in readiness time with 128 files fell to
0.2% in the directory swap control. Small regressions remain possible.

Build both versions with `cargo build --release --locked` and run the
[paired benchmarks and native probes](native-dispatch-performance.md#reproduction).
The [full results](native-dispatch-performance.md) cover local
Rust builds without game clients.

### Busy Lua threads and named getters

A December 12 follow-up compared two Windows releases based on
`b213b83`. Over 200,000 background resumptions with 1,000 active Lua
threads, median server process cycles fell 10.0%. The 10,000-sleeper
case fell 8.1% and the empty control fell 0.6%. Registering 10,000
timers rose from 24 to 26 ms and cancellation rose from 3 to 4 ms.
A 5,000-call `GetResourceMetadata` batch
fell from 4.550 to 2.829 ms and `GetConvar` from 3.363 to 2.382 ms.
All 13 Lua checksums matched. The mixed named batch fell from
1.079 to 0.845 ms and the mixed hash batch from 1.023 to 0.971 ms.
The isolated `GetHashKey` batch rose 11.1%. Eight-worker keep-alive
throughput moved from 6,504 to 6,549 req/s and p95 from 2.424 to
2.358 ms. The paired 128-file median rose 34.2% with unchanged
download code. Results varied across runs.

Build `b213b83` and this revision separately with
`cargo build --release --locked`, then run
`python -B tools/timer_benchmark.py base.exe new.exe timers.json`.
See [full results and reproduction steps](runtime-performance-followup.md)
for Lua, HTTP, startup and the discarded packed read-ahead experiment.

### Earlier timer and streaming changes

On December 12 two Windows release builds ran the same 13 Lua workloads
with matching checksums. The median for 25,000 `GetConvarInt` calls fell
from 11.436 to 6.514 ms. The mixed named batch fell from 1.245 to 1.037 ms.
The mixed hash batch rose from 0.937 to 0.983 ms. Eight-worker keep-alive
throughput moved from 7,095 to 7,030 req/s and p95 from 2.105 to 2.169 ms.

With 10,000 sleeping timers the server used 76.4% fewer process cycles
over 200 observer resumptions. With 1,000 active coroutines it used 7.2%
more. Reverse cancellation fell from 138 to 4 ms and registration increased
from 20 to 23 ms. In 12 alternating pairs the single 32 MiB download fell
from 81.31 to 56.06 ms. The 128-file median rose from 50.68 to 58.67 ms.
Large reads can use up to 768 KiB more buffer space each.

Build the baseline at `22a4733` and the candidate with
`cargo build --release --locked` and keep separate binaries. Run
`python -B tools/timer_benchmark.py base.exe new.exe timers.json`.
[Full measurements and Lua, HTTP and asset reproduction steps](runtime-performance.md)

The 3.85 GB clothing pack started in 29.22 s on stock FXServer under
txAdmin and 3.47 s on the Rust release with an empty server cache. See the
[streaming benchmark](streaming-benchmark.md) for restart times and
measurement conditions.

A December 9 Windows release diagnostic measured 65.0 ms to the first
complete status response with 32 discovered resources and 235.9 ms with all
32 empty resources started. With one resource and 32 MiB of stream assets,
startup took 100.8 ms for one file and 109.1 ms for 128 files. These are
warm-filesystem, Rust-only medians across nine launches per case.
[Reproduction, Lua and HTTP measurements, and optimization priorities](end-to-end-performance.md)

Caching the embedded InvokeNative Lua chunk reduced wrapper setup across 32
started resources from 6.54 to 3.35 ms (18 paired release trials). Median
process launch to verified HTTP readiness moved from 132.06 to 131.04 ms
(36 pairs). [Measurements and reproduction](invoker-wrapper-performance.md)

A follow-up on Windows reduced median native registration across 32 resource
VMs from 76.88 to 63.23 ms. The uninstrumented server returned its first
complete status response in 184.17 ms versus 202.63 ms across two paired
campaigns. The median individual saving was 16.07 ms (31 of 36 pairs faster).
The scalar metamethod workload rose 3.8% in a separate check. Build both
revisions with `cargo build --release --locked` and use the paired runner
in the [native registration report](native-registration-performance.md).

On Windows, compiling the two native argument converter chunks once per
resource VM reduced the median time to the first complete status response
with 32 empty resources started from 239.83 to 142.24 ms (40.7%). The
updated build was faster in all 18 pairs. One-worker fresh-TCP status
throughput in the separate runtime check fell from 83.06 to 75.75 req/s.
Build with `cargo build --release --locked` and run the paired startup
fixture on the baseline and updated executables. [Fixture, reproduction
commands, stage timings and Lua/HTTP results](resource-activation-performance.md)

The [Windows benchmark audit](readme-benchmark-audit.md) reran all four
modes against stock FXServer 38781. The Windows resource-file change reduced
the file workload median by 17.2% (356.625 to 295.233 ms). The audited build
led stock on 23 of 24 pooled primary medians. The registry batch remained
about 3.0% slower at the median.

Windows release measurements on December 1, 2026 compare stock FXServer 38781 with Rust runtime `b56b1f67f`. The prior Rust runtime was `30d5c33e9`. Lua medians pool 18 measured batches, and HTTP throughput medians pool 14 trials. The table also gives the speed ratio in each launch order.

| Workload | Previous Rust | FXServer | Updated Rust | Pooled ratio | Stock first / Rust first |
| --- | ---: | ---: | ---: | ---: | ---: |
| Mixed Lua arithmetic | 1.203 ms | 2.390 ms | 1.151 ms | 2.08x | 2.21x / 1.96x |
| Three cost-11 bcrypt verifications | 285.896 ms | 301.349 ms | 326.985 ms | 0.92x | 0.96x / 0.92x |
| Fresh TCP, one worker | 83 req/s | 103 req/s | 96 req/s | 0.93x | 0.91x / 0.85x |
| Fresh TCP, 32 workers | 6,260 req/s | 4,090 req/s | 4,379 req/s | 1.07x | 1.01x / 0.95x |

1 of these four targets reached a 1.5x lead in both launch orders. Ratios divide stock time by Rust time for Lua and Rust throughput by stock throughput for HTTP. [Full results, Lua and TCP diagnostics](benchmarks.md#mixed-numeric-lua-prototype-and-transport-measurements)

A December 7 repeat on Windows with release `480c878` kept all three
remaining targets open. The cost-11 bcrypt ratios were 1.05× and 0.94×.
Fresh TCP throughput ratios were 0.87× and 0.97× at one worker and 0.96×
and 1.00× at 32 workers. In each pair, the first number is the stock-first
run. [Timings and latency](benchmarks.md#remaining-15-benchmark-targets-on-windows)

With local game sessions enabled, `/dynamic.json` reuses a serialized
response while the player count and status settings stay the same. In an
isolated release test, response preparation fell from 1.36–1.65 µs to
0.078–0.086 µs. The local-game HTTP comparison showed mixed throughput.
The unchanged benchmark still places all three remaining targets below
1.5×. [Cache measurements and Windows TCP results](benchmarks.md#http-write-coalescing-and-live-status-caching)

The December 8 Windows retest on a Ryzen 5 5500 measured the unchanged
cost-11 verifier at 1.12× and 1.03× in the two launch orders. A standalone
full-cost kernel pilot improved on the current kernel but stayed above
both elapsed-time budgets. [Bcrypt, HTTP, and latency measurements](benchmarks.md#synchronous-bcrypt-retest-on-amd-zen-3)

A separate full-cost x86-64 bcrypt candidate reached 1.27× and 1.25×
against stock in the two launch orders. The checked-in release retains
the existing verifier. [Full server and kernel measurements](benchmarks.md#bcrypt-x86-64-round-experiment)

A follow-up reused precomputed key words within each full bcrypt
verification and tested four S-box layouts. The selected cost-11 build
measured 1.23× and 1.27× against stock in the two launch orders.
All 13 Lua checksums matched, including checksum 3 for bcrypt. Fresh
TCP throughput with one worker was 265 and 255 requests/s for Rust
versus 352 and 221 for stock, in stock-first and Rust-first order.
The corresponding Rust p95 latencies were 15.85 and 16.03 ms. The
stock-first candidate verification took 2.0% longer than the previous
BMI2 candidate, and the production verifier remains unchanged.
[Key schedule and layout results](benchmarks.md#bcrypt-key-words-and-s-box-layout)

Set `CFX_BENCH_LICENSE_KEY` in the process environment and run the Windows
benchmark. Repeat each command with `--reverse-order` and a new output filename.

```powershell
cargo build --release --locked
python -B tools/server_benchmark.py --stock C:\path\to\FXServer.exe --rust .\target\release\fxserver-rust.exe --output benchmark.json
python -B tools/server_benchmark.py --stock C:\path\to\FXServer.exe --rust .\target\release\fxserver-rust.exe --kvp-flush --output kvp-flush.json
python -B tools/server_benchmark.py --stock C:\path\to\FXServer.exe --rust .\target\release\fxserver-rust.exe --kvp-misses --output kvp-misses.json
python -B tools/server_benchmark.py --stock C:\path\to\FXServer.exe --rust .\target\release\fxserver-rust.exe --dispatch-only --output dispatch.json
```

A Windows Rust-to-Rust diagnostic found that switching a fixed 127-byte
status response from chunked framing to `Content-Length` increased
32-worker keep-alive throughput by 4.3–4.7% across both launch orders.
Shortening the JSON to 109 bytes with chunked framing changed throughput
by 0.3–0.5%. The diagnostic, latency and CPU measurements, and reproduction
commands are in the [concurrent HTTP investigation](benchmarks.md#concurrent-http-regression-investigation).

[Historical same-host comparison](benchmarks.md#repeat-benchmark-on-the-same-windows-host)

The December 11 loopback retest of Rust `223d385` against FXServer 38781
measured 0.939× and 0.945× for synchronous cost-11 bcrypt, 0.806× and
0.790× for fresh TCP at one worker, and 0.974× and 0.942× at 32 workers,
in stock-first and Rust-first order. All three workloads remain below
the 1.5× target. [Trial counts and latency](benchmarks.md#local-windows-retest-of-bcrypt-and-fresh-tcp)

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

[Reproduce the comparison with stock FXServer](native-compatibility.md#reproduce-the-native-parity-probe).
[Agent workflow](../AGENTS.md) · [Active work](../WORKING.md) · [Apache License 2.0](../LICENSE)
