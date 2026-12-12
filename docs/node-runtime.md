# Node resource host

JavaScript server execution is disabled by default. To enable it for trusted
resources, set an absolute path to the Node executable at the top level of the
server TOML file. The setting applies to every resource on this server.

```toml
node_executable = 'C:\Program Files\nodejs\node.exe'
start_resources = ['demo']
```

The host launches a separate process for each resource with JavaScript server
code. It clears the child environment, restoring only SystemRoot on Windows for
Node crypto initialization. It enables Node permissions without file or
child-process grants, disables native addons, and loads UTF-8 source through
stdin. By default there is no process binding and require accepts
only path and node:path. Their Windows path operations are basename, dirname,
extname, join, normalize, isAbsolute and parse. They receive JSON values and
return JSON results without exposing Node objects. Node's VM and permission
model are defense in depth. Only enable this for code you trust.

Rust resolves explicit files, globs and explicit @resource/path references
through the manifest loader and checks canonical paths against the provider
root. Shared .js scripts run before server .js scripts in one context. Lua in
the same resource runs separately after the JavaScript startup handshake.
Startup fails if a JavaScript file cannot be loaded, the process fails, or the
handshake exceeds five seconds. Each JS source is limited to 4 MiB and the
resource to 256 JavaScript files and 8 MiB total. Node gets a 64 MiB old-space
limit and each VM invocation has a 500 ms timeout.

The current subset includes GetCurrentResourceName, IsDuplicityVersion,
GetResourceState for the current resource, local on/emit and
AddEventHandler/TriggerEvent, console output, setTick, setTimeout, setInterval
and their clear functions. Timers run on resource ticks while scheduled. Own
onResourceStart and onServerResourceStart run during startup. Closing stdin
delivers onResourceStop with up to 250 ms for the process to exit before
forced cleanup. Restart creates a new process. The server checks for a child
exit on its resource tick and stops the resource and dependants.

Startup RegisterCommand calls install handlers through the owning Lua VM's
command registry, including its access checks. During commands and ticks, JS
can call its own resource's Lua exports, emit events to Lua, read or write
Player(id).state properties, and call MumbleIsPlayerMuted or
MumbleSetPlayerMuted. Values must be JSON-compatible. Only the first Lua
export result is returned. Calls are synchronous. Each callback exchange
has a one-second response deadline and allows up to 255 requests. A failed
exchange stops the resource on its next tick.

Scripts can register synchronous JS exports at startup with
`exports(name, handler)`. Lua resources can invoke them using the regular
resource export table. The bridge handles JSON-compatible arguments and one
return value. Promises and function references cannot cross this bridge.
Startup onNet registrations use RegisterNetEvent in the same resource. The
emitNet and IsPlayerAceAllowed bindings use the corresponding Lua handlers.
No live network event comparison has been run. GetConvar and GetConvarInt
read a startup snapshot of replicated convars available to this resource.
GetResourceMetadata supports its own version at index zero.

Other resource states appear as missing. Package loading, Node socket access,
version selection via node_version and general native dispatch are unsupported. Explicit .mjs, .cjs
and managed .dll server scripts fail startup. Client-only scripts do not
require a server runtime.

## Restricted modules for a pinned bundle

A separate per-resource setting enables a small module subset for exactly
one trusted JavaScript source. The hash is checked against the bytes read
for execution on every start. Review a new bundle before updating the hash.
The following example uses OxMySQL 2.14.4.

```toml
node_executable = 'C:\Program Files\nodejs\node.exe'
start_resources = ['oxmysql']

[node_module_sha256]
oxmysql = '510f566ed3145d46a9c437daa0c52410f1995da44edb077d2c67637d3fbbfa0c'
```

The extra modules are implemented inside the resource context. They include
a limited EventEmitter, Uint8Array-based Buffer, timer functions, a monotonic
clock and process.nextTick scheduled as a microtask. The process object has
an empty frozen environment. Selected file, network, TLS and other unsupported
operations throw ERR_ACCESS_DENIED. No package search or host module handles
are available. Keep database passwords out of replicated convars.

## Reproduction on Windows

```powershell
$env:NODE_EXECUTABLE = (Get-Command node).Source
cargo test --locked -j2 node_resource_ -- --ignored --nocapture
$env:PMA_MUTE_JS = 'C:\resources\pma-voice\server\mute.js'
cargo test --locked -j2 node_resource_command -- --ignored --nocapture
$env:OXMYSQL_JS = 'C:\resources\oxmysql\dist\build.js'
cargo test --locked -j2 node_resource_exports -- --ignored --nocapture
cargo test --locked -j2 unavailable_server_runtimes
```

The optional integration tests run actual JavaScript. They exercise shared and
server ordering, isolated globals, local events, stop, restart, tick failure,
startup exceptions and a runaway script. The default test checks rejection
of local explicit and wildcard JavaScript declarations and managed scripts.
These tests do not compare against stock FXServer 38781.

On Windows with Node 26.14.0, the command test also passed with upstream
pma-voice server/mute.js (SHA-256
`f912f939e384330b78a9c6367c603ecc6555163d185fd18be73995af6f328d54`).
It pads the source with whitespace to exercise the larger file limit, supplies
a Lua isValidPlayer export returning a table, and runs muteply 7 1 from the
console. It checks the playerMuted event arguments and observes both the
initial mute and timed unmute at the Lua native boundary. No connected player,
replication or audio delivery was tested.

The export test passed with the unmodified OxMySQL dist/build.js identified
above in a minimal manifest. A separate Lua resource called
`exports.oxmysql:isReady()` before and after the database connection attempt.
Both results were false. The bundle reported ERR_ACCESS_DENIED and its update
check failed. No credentials or external services were used. This verifies
disconnected startup and synchronous readiness only. Database connectivity,
query callbacks, update checks and successful pool creation remain unsupported.

Without OXMYSQL_JS, the same test uses a small fixture whose readiness changes
from false to true on a timer. It also checks a two-argument export and denied
file and socket access. Both variants reject modified source on restart.
