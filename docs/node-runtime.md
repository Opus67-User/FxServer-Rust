# Node resource host

[Node results](resource-host-comparison.md#node-modules-and-callbacks) from the Windows 38781 runs on December 13, 2026.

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
root. Shared .js scripts run before server .js scripts in one context. Lua in
the same resource runs separately after the JavaScript startup handshake.
Startup fails if a JavaScript file cannot be loaded, the process fails, or the
handshake exceeds five seconds. Each JS source is limited to 4 MiB and the
resource to 256 JavaScript files and 8 MiB total. Node gets a 64 MiB old-space
limit and each VM invocation has a 500 ms timeout.

## Events, exports and live state

Ordinary JavaScript resources subscribe through their owning Lua VM.
Commands use its command registry and access checks. Event handlers see
the active source during dispatch. Nested local events restore the original
source. Startup and stop notifications follow the resource lifecycle.
Resource restart creates a new process. Losing the child stops the resource
and its dependants. The reviewed ox_core host has its own startup path.

The host reads live convars, metadata and resource states, including changes
made by Lua. Private values stay hidden. The named native list lives in
[`node.lua`](../src/scripting/node.lua). `Citizen.invokeNative` and
`invokeNativeByHash` send scalar values and result markers to the existing
Lua dispatcher. JavaScript and Lua native coverage are tracked separately.
State bags support reads, writes, change notifications and removal. During
initial startup, watched writes are queued until after synchronous resource
starts and delivered before deferred server-start notifications.

Use `exports(name, handler)` during startup and `exports.other.name(...args)`
to call another resource. Calls support JSON-compatible values, one return
value and top-level function arguments in both directions. Each side retains
its most recent 512 callbacks per resource. The playerConnecting deferral
methods use the same path. An expired reference fails. A synchronous
exchange has a one-second deadline, up to 255 requests and at most 16
nested calls. The startup deadline is five seconds. A failed IPC exchange
stops the resource on its next tick.

A JavaScript export returning a Promise can be called from a yieldable Lua
thread. The host drains settled results on ticks and wakes Lua after the
exchange. An export rejection reaches the caller as an export error.
Stopping the provider rejects outstanding calls.

Each host accepts at most 64 outstanding Promise results. Further export calls
fail until a slot opens. The JSON envelope for each asynchronous result is
limited to 4096 UTF-16 code units to keep the batch below the IPC line limit.
Invalid or oversized results reject their calls.
The event bridge supports onNet, RegisterNetEvent, emitNet and their
server aliases. The MessagePack helpers handle JSON-compatible values
within 32,000 packed bytes and the 65,536-character IPC request limit.
Nested ArrayBuffers and callbacks work in the tested argument trees.
Open work includes callback-bearing return values, general asynchronous
callback graphs, complete Citizen helpers, general Node sockets and stock
comparison with live network events. The local player-token helper has
no authenticated provider. Declare a .js entry script. Direct .mjs and
.cjs declarations leave the resource started without executing the files.
The [managed host](mono-runtime.md) handles classic DLLs.

## Stock Windows 38781 comparison

On 2026-12-13 the following independent loopback fixtures produced
matching ordered records, including one completion marker per fixture.

| Fixture | Records | Observations |
| --- | ---: | --- |
| [Node bridge](../tests/fixtures/node_bridge) | 66 | Lua and JS callbacks, nested events, convars, metadata, KVP, state and startup |
| [Node API](../tests/fixtures/node_contract) | 39 | Listener removal, duplicate handlers, timers, MessagePack, eight hash calls, error and result types |
| [Packages](../tests/fixtures/node_packages) | 38 | Entry roots, nested imports, exports, self-reference, conditions, cache and error codes |
| [Extended](../tests/fixtures/node_extended) | 14 | Package conditions, synchronous ES modules, binary values, hashes and callbacks |
| [Pending](../tests/fixtures/node_pending) | 3 | Awaited callbacks from Lua |
| [Nested](../tests/fixtures/node_nested) | 8 | ArrayBuffers and function arguments in events and exports |
| [Module graph](../tests/fixtures/node_graph) | 8 | Synchronous require, rejection before side effects and dynamic import failure |
| [Direct scripts](../tests/fixtures/node_direct) | 5 | Execution marker and startup state for .js, .cjs and .mjs declarations |
| [Lua startup](../tests/fixtures/startup_bags) | 14 | Immediate writes, queued changes, handler removal, old values and lifecycle order |

For stock, copy each fixture's resource folders into a separate server-data
resources directory. Execute its server.cfg after loopback endpoints, private
listing settings, legacy OneSync, population off and build 3889. Use a private
temporary license configuration. Compare the lines from `CHECK|` onwards to
`expected.txt`. The bridge sequences the state read with a Lua event.
Independent timers had the same values but could run in different orders.
A separate enumeration of Citizen properties differed, including canonical
function references and temporary paths. These counts describe the fixtures.

```powershell
$env:NODE_EXECUTABLE = (Get-Command node).Source
cargo test --locked node_resource_ -- --ignored
cargo test --locked startup_state_bags_match_stock
```

## Server natives and compiled TypeScript

Build TypeScript against the [FiveM server typings](https://docs.fivem.net/docs/scripting-manual/runtimes/javascript/#typescript-support)
and point `server_script` at the emitted JavaScript. The local Aurum probes
use the named and hash native entry points and read `42` through
`exports.ox_lib.dbFindOne`. The named bridge also installs the available
server bindings that accept JSON-compatible arguments.

The dedicated `ox_lib` SQLite host uses resource-local state lookup to keep
the optional framework user system separate from the verified SQLite path.
It accepts the pinned stock 3.43.2 bundle and the reviewed Aurum bundle
labeled 3.42.2.

The reviewed sd-phone 1.1.4 startup scripts can load the restricted crypto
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

For unpinned resources without explicit `node_module` metadata, Rust
loads local JS, CJS and JSON sources on first use. Each lookup checks
the canonical path against the resource root. The host caches sources and
misses for the life of the process. Install dependencies before starting.
The file and byte limits apply to loaded sources, including package.json.
The lookup limit is 4096 per process. A resource with an unused file larger
than 4 MiB started in the integration test. Importing that file failed.

The entry require function resolves from the resource root. Dependencies
resolve relative to their own file. They can use package imports, package
self-references, nested dependencies, conditional arrays and wildcard
targets. Entry scripts do not inherit package imports. Paths reported by
require.resolve and require.cache are relative to the resource.

The [npm probe](../tests/fixtures/npm_probe) covers a scoped package,
nested node and require conditions, exact and single-star subpaths,
JSON, blocked subpaths, invalid targets and an unused ESM entry.
The implementation covers a subset of Node resolution. It does not
support all exports precedence rules, asynchronous ESM execution,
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
profile rejects extra dependencies. General npm installation, asynchronous ESM and native addons remain unsupported.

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
