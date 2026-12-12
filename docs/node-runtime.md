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
stdin. The context has no process or require bindings. Node's VM and permission
model are defense in depth. Only enable this for code you trust.

Rust resolves explicit files, globs and explicit @resource/path references
through the manifest loader and checks canonical paths against the provider
root. Shared .js scripts run before server .js scripts in one context. Lua in
the same resource runs separately after the JavaScript startup handshake.
Startup fails if a JavaScript file cannot be loaded, the process fails, or the
handshake exceeds five seconds. Each source is limited to 1 MiB and the
resource to 256 JavaScript files and 8 MiB total. Node gets a 64 MiB old-space
limit and each VM invocation has a 500 ms timeout.

The current subset includes GetCurrentResourceName, IsDuplicityVersion,
GetResourceState for the current resource, local on/emit and
AddEventHandler/TriggerEvent, console output, setTick, setTimeout, setInterval
and their clear functions. Timers use a child-local 16 ms interval. Own
onResourceStart and onServerResourceStart run during startup. Closing stdin
delivers onResourceStop with up to 250 ms for the process to exit before
forced cleanup. Restart creates a new process. The server checks for a child
exit on its resource tick and stops the resource and dependants.

Other resource states appear as missing. There is no cross-resource or Lua
event bridge, networking, package loading, version selection via node_version,
exports, native dispatcher or full FXServer compatibility. Explicit .mjs, .cjs
and managed .dll server scripts fail startup. Client-only scripts do not
require a server runtime.

## Reproduction on Windows

```powershell
$env:NODE_EXECUTABLE = (Get-Command node).Source
cargo test --locked -j2 node_resource_lifecycle -- --ignored --nocapture
cargo test --locked -j2 unavailable_server_runtimes
```

The optional integration test runs actual JavaScript. It exercises shared and
server ordering, isolated globals, local events, stop, restart, tick failure,
startup exceptions and a runaway script. The default test checks rejection
of local explicit and wildcard JavaScript declarations and managed scripts.
These tests do not compare against stock FXServer 38781.
