# Windows FxDK resource control

Start a trusted SDK pipe owner first. Use a unique unpredictable suffix per
session and restrict the pipe to the operator. Run `fxserver-rust.exe -fxdk SUFFIX`
from a directory containing the project's `resources` and optional
`server.toml`. The process connects to
`\\.\pipe\cfx-fxdk-fxserver-ipc-SUFFIX`. The owner has console authority
through `cmd`. The server requires loopback listeners and sets the SDK mode
flags, LAN mode, a two-player limit and the GUI disable flag. Select gameplay
and OneSync settings separately in the project configuration.

## Windows build 38781 comparison

Create a `cerulean` GTA V resource called `fxdk_test` whose server script prints
a marker. Leave it stopped at startup. Use separate working directories and
a fresh pipe for each executable. For Rust use `bind='127.0.0.1:0'`. Send each
UTF-8 JSON frame prefixed with its byte count as a little-endian uint32.
Replace the example path with the canonical directory for that run.

| Request | Observed reply sequence on both servers |
| --- | --- |
| `[3,"initDone",null]` | `started`, `ready` events with null data |
| `[0,"load",1,["file:///D:/project/resources/fxdk_test#fxdk_test"]]` | success map with the supplied URL set to true |
| `[0,"start",2,"fxdk_test"]` | `resource-start`, true |
| `[0,"restart",3,"fxdk_test"]` | `resource-stop`, `resource-start`, true |
| `[0,"stop",4,"fxdk_test"]` | `resource-stop`, true |
| `[0,"start",5,"unknown_fixture"]` | error `resource is not loaded` |
| `[0,"unload",6,["fxdk_test"]]` | null |

All 12 selected event and RPC frames matched in order. The capture selected
the four event names above and RPC responses only. Both processes exited
within six seconds of `[3,"cmd","quit"]`. Stock exited with code 1 and Rust
with code 0. Run `cargo test --locked --test fxdk` on Windows for the Rust
regression, including fragmented writes, rejection of a mismatched directory
and refusal to start an unloaded resource.

Rust limits loads to resources already discovered under the configured root.
Unload stops the resource and removes SDK access while preserving the server
catalog entry. External mounts, reload, command enumeration, console output
and resource data streams, GUI viewers and a live SDK game session remain open.
See the [pinned SDK implementation](https://github.com/citizenfx/fivem/tree/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-fxdk/src).
