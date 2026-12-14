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
moving the server. Local game sessions require loopback endpoints.
For the packaged server, see [txAdmin](txadmin.md) and [Asset Escrow](asset-escrow.md).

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
3889 clients negotiated UDP. The [Opus check](local-mumble-voice.md#two-client-mumble-audio-check)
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
its Lua chat resource. The [portable dashboard](txadmin.md) supplies its own monitor.
See [build tasks](resource-host-comparison.md#builders-and-chat) for yarn and webpack.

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
executable from that folder. Ordinary `exec` paths resolve from the working
directory. [Resource CFG paths](txadmin.md#load-configuration-from-a-resource) start with `@resource/`. See the [startup command results and scope](native-compatibility.md#startup-cfg-command-processing).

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
[native inventory](server-native-inventory.csv) and [FXServer 38781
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

[Benchmarks and reproduction steps](benchmarks.md)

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
[Agent workflow](../AGENTS.md) · [Apache License 2.0](../LICENSE)
