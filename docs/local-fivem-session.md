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

The Windows FiveM 38781/canary and GTA V Legacy 3889 test used a normal
FiveM process and a second process started with `-cl2`, both against
`127.0.0.1:30120`. The prototype uses legacy peer routing.

- Before the host startup gate, both clients received separate IDs and
  recorded local spawns. Both initially tried to host and the session
  became unstable.
- With the startup gate, the first client received server ID 1, elected
  itself host, and verified its spawn. The second received server ID 2
  and host ID 1. The server reported two concurrent connected players.
- The second client reached `HS_START_JOINING` but did not complete the
  GTA session join. The client processes encountered launch or GTA crash
  errors during retries. The live test did not verify both players
  spawned in a shared world or observing each other.

The automated tests use two independent ENet peers to verify startup
queuing, peer routing in both directions, disconnect cleanup, and a
surviving peer's host election. These tests run in debug and release.
The [FiveM two-client guide](https://docs.fivem.net/docs/client-manual/running-two-fivem-clients/)
documents the second-instance launch option.
