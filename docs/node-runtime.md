# Node resource host

For real SQL connections with the pinned OxMySQL release, see
[local MySQL setup and tests](local-mysql.md). The general host and
restricted module profile below operate without that option.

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
root. Shared `.js` scripts run before server `.js` scripts in one context.
The regular Node host starts after Lua initialization in the same resource,
so top-level JavaScript can call registered natives and Lua exports. Startup
fails if a JavaScript file cannot be loaded, the process fails, or the
handshake exceeds five seconds. Each JS source is limited to 4 MiB and the
resource to 256 JavaScript files and 8 MiB total. Node gets a 64 MiB old-space
limit and each VM invocation has a 500 ms timeout.

The current subset includes GetCurrentResourceName, IsDuplicityVersion,
resource state lookup, local on/emit and
AddEventHandler/TriggerEvent, console output, setTick, setImmediate, setTimeout, setInterval
and their clear functions. Timers run on resource ticks while scheduled. Own
onResourceStart and onServerResourceStart run during startup. Closing stdin
delivers onResourceStop with up to 250 ms for the process to exit before
forced cleanup. Restart creates a new process. The server checks for a child
exit on its resource tick and stops the resource and dependants.

Startup RegisterCommand calls install handlers through the owning Lua VM's
command registry, including its access checks. During commands and ticks, JS
can emit events to Lua, read or write
Player(id).state and GlobalState properties, and call MumbleIsPlayerMuted or
MumbleSetPlayerMuted. Values must be JSON-compatible. Only the first Lua
export result is returned. Calls are synchronous. Each callback exchange
has a one-second response deadline and allows up to 255 requests. A failed
exchange stops the resource on its next tick.

Scripts can register JS exports at startup with `exports(name, handler)`.
Lua resources can invoke them using the regular resource export table. The
bridge handles JSON-compatible arguments and one return value. Function
references are unsupported. For a returned JavaScript Promise, the provider
uses Citizen.Await. Call from a yieldable Lua thread. The host drains settled
results on resource ticks and wakes Lua only after the IPC exchange completes.
A resumed caller can invoke another export immediately. Rejection raises the
JS reason in the provider and reaches the caller as the usual export error.
Stopping the provider rejects outstanding calls.

Each host accepts at most 64 outstanding Promise results. Further export calls
fail until a slot opens. The JSON envelope for each asynchronous result is
limited to 4096 UTF-16 code units to keep the batch below the IPC line limit.
Invalid or oversized results reject their calls.
Startup onNet registrations use RegisterNetEvent in the same resource. The
emitNet and IsPlayerAceAllowed bindings use the corresponding Lua handlers.
No live network event comparison has been run. GetConvar and GetConvarInt
read a startup snapshot of replicated convars available to this resource.
`GetResourceMetadata` and `GetResourceState` can query other resources through
the Lua registry. Node socket access remains restricted to its dedicated
profiles.
Explicit .mjs and .cjs server scripts fail startup. The [managed host](mono-runtime.md)
handles classic DLLs independently. Client-only scripts do not require a
server runtime.

## Server natives and compiled TypeScript

The general Node host installs named functions for implemented server natives
with JSON-compatible arguments and results. Calls can run at startup, in
commands and on ticks. For supported raw calls use `Citizen.invokeNative`
with a numeric or hexadecimal string hash. `Citizen.invokeNativeByHash`
accepts separate high and low 32-bit words. Result requests include integer,
long, float, string, vector and object. Vector results become JavaScript
arrays. Native errors reach the caller as JavaScript errors.

The native bridge reuses the owning Lua resource's handlers and permissions.
General native dispatch covers single results. Pointer arguments, native
function references and binary payloads require dedicated adapters. The
JavaScript convar getters read the resource's replicated snapshot. The dedicated
ox_lib host also reads the server convars used by its security advisories.
The bridge excludes raw convar reads. `exports.resourceName.exportName(...)`
uses the corresponding resource export and supports a synchronous,
JSON-compatible result. Use `exports(name, handler)` to publish an export.
The OxMySQL query, single, scalar, insert, update, prepare, rawExecute, and
transaction exports also accept a JavaScript callback. Each resource can have
up to 64 outstanding database callbacks.

Use the [official FiveM server typings](https://docs.fivem.net/docs/scripting-manual/runtimes/javascript/#typescript-support)
from `@citizenfx/server` when compiling TypeScript. Set your resource manifest
to the emitted `.js` entry point, for example `server_script 'dist/server.js'`.
Use a CommonJS build when the source includes module imports.

```js
const model = GetHashKey('adder');
const sameModel = Citizen.invokeNative('0x98eff6f1', 'adder', Citizen.resultAsInteger());
const row = exports.ox_lib.dbFindOne('SELECT 41 + 1 AS answer');
```

For the SQLite example, add `dependency 'ox_lib'` to the resource manifest
and follow the [ox_lib installation steps](txadmin.md#esx-with-ox_lib-in-preview-5).

On 2026-12-13, an isolated Windows server with Node 26.13.1 started the
original `ox_lib` 3.43.2 release and separately a copy of the local Aurum
resource labeled 3.42.2. The latter uses the same server modules and schema.
Its rebuilt entry module differs in build comments, and its reviewed bundle
digest is checked independently. The JavaScript and TypeScript 6.0.3 probes
each returned `42` through `ox_lib:dbFindOne`, and `GetAllObjects` returned an
empty array on a tick. The JavaScript probe also verified named and hash native
calls and a same-resource KVP round trip. The TypeScript probe type-checked
against `@citizenfx/server` 2.0.38781-1 before execution. Both runs used new
SQLite databases and loopback endpoints.

The dedicated `ox_lib` SQLite host retains its resource-local state lookup.
The reviewed bundle uses that lookup at initialization to select an optional
framework user system. The general Node host can discover other resources.
Adding a discoverable `es_extended` manifest to the Aurum bundle probe
previously raised `ReferenceError: setImmediate is not defined`. With the
resource-local lookup restored, both probes returned `42` again.

## sd-phone on the local server

The reviewed sd-phone 1.1.4 startup scripts can load a restricted crypto
module and their bundled bcrypt verifier. The profile keeps the Node process
permission model and does not grant network access. The in-process media relay
and Node HTTPS uploads are unavailable on this profile.

## Node version selection

The default `node_executable` still enables JavaScript. Optionally map
manifest `node_version` values to absolute executable paths. Example:

```toml
node_executable = 'C:\Program Files\nodejs\node.exe'

[node_versions]
"22" = 'C:\runtimes\node22\node.exe'
```

The general host selects an exact configured major version. It checks the
child's reported major before running resource code. Mismatches fail the
resource. Missing or unmapped versions use the default. The separate
`local_oxmysql` profile always uses the default executable because it needs
the network permission switch. Only trusted executables supporting the
host's permission flags are suitable. The tested mapping used Node 22.24.0
and the default was 26.14.0. Setting the 22 path to the version 26 binary
failed startup as expected.

## Installed CommonJS packages

For unpinned JS resources with no explicit `node_module` entries the
host now discovers JS, CJS and JSON files in the resource's own
`node_modules` tree. It takes a snapshot during startup and compiles
dependency code only on first use. Unused ESM files can coexist with
CommonJS. Source limits apply to the snapshot, including unused files.
The glob walker also limits matches to 4096. Use explicit declarations
for larger trees. Dependencies must already be installed.

The [npm probe](../tests/fixtures/npm_probe) covers a scoped package,
nested node and require conditions, exact and single-star subpaths,
JSON, blocked subpaths, invalid targets and an unused ESM entry.
The implementation covers a subset of Node resolution. It does not
support all exports precedence rules, package imports, ESM execution,
install scripts or a general npm CLI. The stock and Rust comparison also
loaded an unmodified local copy of `balanced-match` 4.0.4. To reproduce
the extra marker, copy that package to the fixture's `node_modules` in
a temporary resource directory and append this to the entry file.

```js
const {balanced} = require('balanced-match');
if (balanced('{', '}', 'a{b{c}}d').body !== 'b{c}') throw Error('Installed package failed');
console.log('NPM|installed');
```

## Resource-local CommonJS

To limit the snapshot to explicit files, declare dependency sources using the port's
`node_module` metadata. This lists private server inputs without publishing
them as client files. Install dependencies before launching the server.
The [executable example](../tests/fixtures/commonjs_probe/fxmanifest.lua)
loads a package with a nested dependency and relative imports.

```lua
node_module 'node_modules/probe/package.json'
node_module 'node_modules/probe/lib/*.js'
node_module 'node_modules/probe/lib/data.json'
node_module 'node_modules/probe/node_modules/nested/index.js'
server_script 'server/main.js'
```

The loader handles explicit relative imports, package main files, directory
indexes, JavaScript and JSON. Dependencies get their own module wrapper and
relative require function. The resource cache exposes partial exports during
cycles and drops failed entries. Files must resolve under the resource root
and share the existing source size and count limits. The pinned module
profile rejects extra dependencies. General npm installation, ESM and native addons remain unsupported. The global require used
by top-level scripts is relative to the most recently evaluated entry script.
Capture it locally for deferred calls from an earlier entry script.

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
check failed. Its awaitConnection export remained pending across ticks and
the waiting Lua thread observed an error on resource stop. No credentials or
external services were used. This verifies disconnected startup, readiness
and a pending connection wait in the restricted profile. The dedicated
database profile supports pool creation and query callbacks with update
checks disabled.

Without OXMYSQL_JS, the same test uses a small fixture whose readiness changes
from false to true on a timer. It also checks a two-argument export and denied
file and socket access. Immediate, delayed, chained and rejected Promises are
covered. With one connection wait and 63 delayed results, the next export
fails until the batch drains. All 63 callers receive their own value. Both
variants reject modified source on restart.
