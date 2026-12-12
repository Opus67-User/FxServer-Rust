# Windows starter resources

The [installer](../tools/setup-server.ps1) keeps the default
[local setup](windows-server-data.md) independent of any FXServer installation.
To enable system chat on a fresh install, point it at a trusted local
FXServer system resources directory. For example, from the repository root

```powershell
powershell.exe -NoProfile -File tools/setup-server.ps1 -Destination server-data -SystemResourcesDir "C:\FXServer\citizen\system_resources"
python -B tools/check_server_setup.py server-data
```

Setup checks the chat manifest, client and server Lua files and built UI
entry files before building. It writes the absolute directory to
`system_resources_dir` in the generated TOML, enables
`resources_useSystemChat` and adds `ensure chat` in the CFG. Keep the
external directory available. Resource discovery scans it at startup.
If either configuration file already exists, setup preserves it and
skips automatic chat configuration. To enable chat manually, set
`system_resources_dir = "C:/FXServer/citizen/system_resources"` in
`server.toml`, change `set resources_useSystemChat 0` to
`set resources_useSystemChat 1` and add `ensure chat` to `server.cfg`.

## Why hardcap is listed

The pinned [FXServer HTTP handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/InfoHttpHandler.cpp#L84-L96)
always places `hardcap` first in `/info.json` and skips a second copy.
[GetResourceState](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/ResourceScriptFunctions.cpp#L278-L288)
looks up an actual resource and returns `missing` if absent.
CitizenFX [removed the legacy resources](https://github.com/citizenfx/cfx-server-data/commit/bfc8ccb8e903daa7484b1430a0955586574e6bf7)
`hardcap`, `sessionmanager` and `rconlog` before the
[pinned starter archive](https://github.com/citizenfx/cfx-server-data/tree/bb4991a608977650e59c647961dcf39d7ea98599).
The installer therefore leaves all three absent. Rust maintains
[capacity in the session table](../src/server/sessions.rs).

## Verification

The [setup probe](../tools/check_server_setup.py) runs a temporary copy
of the installed starter with isolated loopback endpoints. It adds a
Lua probe to the temporary example resource and checks the exact status
resource set, Lua state and client archive list independently. It fills
32 pending admission slots with distinct GUIDs and checks that the 33rd
request receives the server-full error. With chat enabled it sends
`say setup-message` and requires exactly one matching `chatMessage`
event from console.

On Windows on 2026-12-12, a fresh default install passed with six
archives. A separate copy using manually configured local system chat
passed with seven archives and one console event. Both exposed one
`hardcap` status entry, returned `missing` in Lua and refused admission
33. Setup rejected a missing chat manifest before creating a destination.
A second run used `-SystemResourcesDir` with the installed system resources.
The automatic configuration passed the same seven archive and console checks.
The release binary from the integrated revision `7948f78bd` passed the probe
in both fresh folders. Rerunning setup with the chat option on the existing
default folder preserved both configuration files byte for byte.

These are Rust loopback results. The stock comparison above is based on
source inspection. No live FXServer, GTA client, chat UI or 32-player
session was tested in this check.
