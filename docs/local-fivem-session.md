# Local FiveM session

On December 1, 2026, the Windows FiveM 38781/canary client with GTA V build
3889 joined the native Rust server at `127.0.0.1:30120`. Both TCP and UDP were
owned by the same `fxserver-rust.exe` process.

1. Run `pwsh -NoProfile -File .\tools\start-fivem.ps1` from the repository root.
   The launcher uses `server.local-game.toml`.
2. Connect with **Connect to localhost on LAN** or
   `connect 127.0.0.1:30120` in the FiveM console.
3. In the FiveM client log, check for `Mounted rust_spawn (1 of 1)` and
   `[FxServer-Rust] Local player spawned at Legion Square`.

The live test used a debug build of the integrated local server. The client
log recorded the resource download and mount, the game transitioning to
`HS_HOSTED`, and the spawn confirmation. The spawn script logs success after
confirming collision is loaded, the ped is alive and visible within five
meters of the spawn point, player controls are enabled, and the screen has
faded in.

The release test suite covers the HTTP admission and archived resource
download through the executable. It also exercises the ENet connect exchange,
legacy frame and host election, and token revocation on quit over loopback UDP.

Local game mode follows the stock LAN configuration for a one-player,
loopback-only instance. The built-in resource uses the client's existing
legacy game host. Public signed admission, multiplayer replication, and
general resource packaging remain separate work. The
[Cfx.re server commands](https://docs.fivem.net/docs/server-manual/server-commands/#sv_lan-truefalse)
describe the reference LAN mode.

## Two-client multiplayer verification

On Windows, FiveM 38781/canary completed a two-client session with the GTA V
Legacy 3258 executable on December 1, 2026. A normal FiveM process and its
`-cl2` counterpart received distinct server IDs. Both spawned at Legion
Square. Each client's spawn resource detected the other player's living,
visible ped, and the server roster showed both IDs at the same time.

Start the Rust launcher, then start the normal FiveM client and the second
instance using `-cl2 -b3258`. The clients must be disconnected and the
3258 executable must have been selected by FiveM before running the probe.
The standard connection can ask FiveM to switch builds on the first launch.
From the repository root, run the no-UI probe.

```powershell
pwsh -NoProfile -File .\tools\live_fivem_pair.ps1
```

The probe uses the regular and secondary loopback DevCon ports and requires
fresh spawn and mutual visibility markers plus both live server roster
entries. The [FiveM two-client guide](https://docs.fivem.net/docs/client-manual/running-two-fivem-clients/)
documents the second-instance launch option.

### GTA V Legacy 3889 join failure

Two 3889 clients both reached ENet on the Rust server. The first client
spawned, but the second entered `HS_START_JOINING` and failed inside the
native GTA join path. A local minidump recorded an access violation
(`0xC0000005`) at `GTA5_b3889.exe+115AFB0`. The same fault was captured on
the game instance that attempted to join during the earlier host race.

On the same machine and with the same Rust server implementation, selecting
the real 3258 executable let the second client reach `HS_JOINED` and made
both players visible. The launcher pins the working build using the
documented legacy executable selection. The underlying 3889 client fault
remains open. The stock control below required a server registration key.
[Legacy P2P issue](https://github.com/citizenfx/fivem/issues/2509)

The automated ENet tests independently verify host-startup queuing,
bidirectional peer routing, disconnect cleanup, and a surviving peer's
host election. Set `FXSERVER_RUST_LOG_TRANSPORT=1` before launching Rust
to collect per-peer routing counts on live runs.

### FXServer 38781 executable selection

On December 9, 2026, the Rust `d173fef` comparison used the 3258
executables, eight slots, `sv_defaultGameBuild = ""` and
`sv_replaceExeToSwitchBuilds = "true"`. Both real 3258 processes received
`connectOK` with distinct IDs. The primary spawned. The comparison driver
timed out while querying DevCon listener ownership before it could verify
the secondary spawn. A subsequent run stalled during the FiveM
launcher's executable switch.

Stock FXServer 38781 advertised `onesync_enabled = false` and
`sv_enforceGameBuild = 3258` on loopback. Its default executable build
was 3889. The primary client initially ran the 3258 executable, switched
to the 3889 executable at connection time, and spawned. Adding
`set sv_defaultGameBuild 3258` produced a stock warning that this
internal variable cannot be changed. Equivalent two-client coverage
with the physical 3258 executable remains open.
