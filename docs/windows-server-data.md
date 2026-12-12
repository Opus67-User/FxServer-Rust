# Windows server-data verification

The [installer](../tools/setup-server.ps1) prepares a local GTA V Legacy 3889
server. It uses the [CitizenFX data archive](https://github.com/citizenfx/cfx-server-data/tree/bb4991a608977650e59c647961dcf39d7ea98599)
at `bb4991a608977650e59c647961dcf39d7ea98599` and the
[65,536-byte OneSync dictionary](onesync-wire.md#client-dictionary).
It checks each download against the digest in the installer. Only the
named files for five base resources are extracted. The example resource
comes from this repository. The generated tree is local to the installation.

## Reproduce the setup check

Use the [Windows prerequisites](../README.md#set-up-a-local-fivem-server-on-windows) and run `setup.cmd`
from a clean checkout. After the server starts, enter `quit` and run

```powershell
python -B tools/check_server_setup.py server-data
```

The probe copies the starter configuration and resources into a temporary
directory, selects a free loopback port and starts the installed `run.cmd`.
It verifies the resource names, Freeroam map and capacity, an empty roster,
UDP discovery, local OneSync admission and every advertised RPF2 archive
against its SHA-1. It sends a console quit and checks the exit code.

On Windows on 2026-12-12, six archives passed on a fresh install and seven
passed with the stock system chat added. Running setup again retained an
edited CFG. A 65,536-byte file filled with zeros failed the dictionary
digest check before the executable was installed. A separate launch used
the release executable from the integrated Rust revision `23976c6`.

## Live client check

For the optional chat test, use the system resources directory from a
local FXServer installation, set `resources_useSystemChat` to `1` and add
`ensure chat` in the CFG. Copy the
[spawncheck resource](../tests/live_freeroam/spawncheck) into the test
server's resources folder and add `ensure spawncheck` at the end of the
CFG. Connect a GTA V Legacy 3889 client to the configured endpoint.

The first run revealed that the stock chat resource calls `GetPlayers()`
after a 500 ms wait. The [Lua roster helpers](../src/scripting/natives/players.lua)
now enumerate the existing player and identifier natives in index order,
following the [CitizenFX scheduler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/data/shared/citizen/scripting/lua/scheduler.lua).
They return fresh tables and preserve the player ID strings.

With the integrated binary, the server printed `FXBASE_ROSTER_OK count=0`
and then `FXBASE_ROSTER_OK count=1`. The client received server ID 1,
slot 128, reached `HS_HOSTED` and printed
`FXBASE_SPAWN_OK id=1 distance=0.69`. The probe required a living,
visible player, enabled controls, a faded-in screen and loaded collision
within five metres of the selected spawn. The server reported Freeroam
on `fivem-map-hipster` and no chat Lua error. The client log also showed
duplicate-player notices and an unspecified exception before spawn.
The test did not verify audible voice, chat UI rendering, 32 simultaneous
players, off-host admission or production registration.

## Integration checks

Formatting and Clippy passed. Debug and release each passed 317 Rust tests
with 44 ignored. The Python suite passed 13 tests and skipped four. The
inventory validated 385 hashes, four aliases and 78 RPC entries. The Lua
startup fixture emitted 63 observations. The stored MessagePack comparison
matched 72 observations, excluding the two completion markers.

The [OneSync replay](onesync-wire.md#local-replay-without-a-game-client)
matched 956 stable records with zero failed runs. At both ID widths the
tool separately reports three pending-deletion records. The named result
was false in both captures. The two saved hash results were 1 while Rust
returned false and integer zero. No fresh stock FXServer 38781 comparison
was run without a registration key.
