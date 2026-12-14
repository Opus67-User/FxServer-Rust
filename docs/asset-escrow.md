# Asset Escrow on the local Rust server

The optional Windows x64 bridge uses the original Cfx components to
authenticate the server, run trusted Lua resources, check client assets, admit signed
FiveM clients and serve their files. The Rust host owns the game, HTTP,
UDP, sessions and OneSync. It starts a second copy of the Rust executable
as an isolated resource worker. Neither process launches the stock
executable or starts a stock game loop.

This is an experimental, build-specific integration for local testing.
It requires a valid server registration key, connectivity to Cfx and a
[legitimate entitlement](https://docs.fivem.net/docs/server-manual/asset-escrow/).
It does not establish Adhesive gameplay enforcement, general support
for encrypted server scripts or production readiness.

## Portable release

### txAdmin on Preview 11

1. Stop the dashboard and game. Replace the top-level `FXServer.exe`
   or put it in a fresh writable folder on Windows 11 x64. Double-click
   it and complete txAdmin setup.
2. Install the entire licensed resource in the active profile's
   `resources\[local]`, including its hidden `.fxap`. Put `sv_licenseKey`
   in the private server CFG or a private CFG included with `exec`.
   Add the resource's `ensure` command. For server or shared scripts,
   configure [trusted Lua resources](#trusted-lua-resources) in that
   profile's `server.toml`.
3. Start or restart the game from txAdmin. Check for
   `Cfx license authentication succeeded` and the resource startup
   result. Connect with a signed FiveM client on loopback.

The launcher installs the shared-CRT Rust child in `txRuntime`.
The child reads the selected profile on every start. The worker
verifies the existing Cfx components before receiving a key.
Authentication failure stops startup. A missing key leaves ordinary
local development available. Protected assets remain unavailable
and a nonempty trusted Lua list requires a key. The launcher removes
`CFX_BENCH_LICENSE_KEY` from the dashboard environment. Do not put
registration keys on the command line.

### Standalone

`FXServer.exe --setup` creates the base files. Use `FXServer.exe --escrow`
for a separate licensed launch without txAdmin. This mode also accepts
`CFX_BENCH_LICENSE_KEY` and installs components in `escrowRuntime`.

### Managed startup checks

Preview 11 served the txAdmin setup page on 40120. The installed
child was exercised directly with `+set txAdminServerMode true +exec
server.cfg` and an in-memory test key, without an Escrow argument.
The local profile ran eight resources including monitor. The nested
profile CFG test used synthetic values and checked failure before
listening. A no-key development start succeeded. Dashboard enrollment,
authenticated panel controls and live clients were outside this test.

The isolated [RoadPhone shared check](#encrypted-shared-lua) passed
with the monitor active before and after the resource restart. Cfx rejected
tuff-hud with the current key in both managed and standalone runs without giving a specific
reason. Prior successful HUD checks used a different registration key.

To test a licensed resource on the installed child in a temporary
profile, pass `--txadmin-child` to the verifier, use `txRuntime` as
the artifact directory and `txRuntime\FXServer.exe` as the binary.

### Upgrading Preview 9

Stop the server and replace only the top-level `FXServer.exe`. Leave
`server.cfg`, `server.toml`, resources and `escrowRuntime` in place.
Start `FXServer.exe --escrow` again. The launcher replaces the old
Rust host automatically. An executed private CFG or the environment
variable above still needs to supply a valid registration key.

Preview 9 copied the static CRT launcher into the worker directory.
CoreRT requires the shared MSVC runtime, so the worker exited before
accepting the key. The parent reported `failed to fill whole buffer`.
A missing-key test stopped too early to catch this failure.

Preview 10 embeds a separate shared CRT Rust host. Run
`python -B tools/check_escrow_bootstrap.py path/to/FXServer.exe`
on Windows to test a clean download and replacement of a stale child.
The check requires the worker's 38781 readiness message without sending
a key. In a separate licensed upgrade test, two starts authenticated
and served eight resources on loopback. Both preserved the edited
hostname and reused the installed components. The second start left
the child binary untouched. The licensed Lua checks below used the
development executable.

The Preview 8 ZIP passed a fresh install and a second launch from a path
with spaces. Both launches authenticated, started the licensed ped with
the base resources, stopped and restarted the ped, then exited cleanly.
The second launch reused the downloads. The standalone setup probe also
verified all seven archives including the OneSync client package
`rust_blips`, 32 pending admissions and refusal of the 33rd. Debug and
release each passed 422 tests with 67 ignored. Live client measurements
below used the bridge before packaging.

## Build and run

Use an unmodified Windows Legacy artifact, either 38781 (reference) or
38790. Extract it to a private directory outside the resources tree.
Keep the original `components.json`, the 99 top-level DLLs and the
complete `citizen` directory together. The original executable is
unnecessary. Do not mix builds or add other DLLs to this directory.

Install Git, Windows Python 3.12+, Rust with the x64 MSVC target and
Visual Studio 2022 C++ build tools with a Windows SDK. Start in the
repository root and run the [builder](../tools/build_escrow.py).

```powershell
$artifact = 'C:\Cfx\38781'
python -B tools/build_escrow.py $artifact
Copy-Item target\release\fxserver-rust.exe $artifact
```

If `CARGO_TARGET_DIR` is set, copy the executable from its `release`
directory. The builder checks the DLL set, downloads the pinned public
Cfx sources and required submodules to a private build cache, compiles
the bridge, and embeds it in the Rust executable. Run it again after
changing C++ code. A normal Cargo build omits the optional bridge.
To run developer checks with it, use `--bridge-only` and set
`CFX_ESCROW_BRIDGE` to the printed DLL path for those Cargo commands.

Use a separate server-data directory with a private `server.cfg` and
the licensed resource under `resources`, including its original hidden
`.fxap` file. This example preserves the supplied directory name.

```cfg
sv_maxclients 2
sv_registerMulticastDns false
ensure "fat cop ped"
```

Supply the registration key through an existing private CFG entry
(`sv_licenseKey`) or the process environment variable
`CFX_BENCH_LICENSE_KEY`. Never pass the key on a command line or
commit it. Start from the server-data directory.

```powershell
& 'C:\Cfx\38781\fxserver-rust.exe' --cfx-escrow +exec server.cfg
```

For a custom port or OneSync, use a local `server.toml` and put it
before `+exec`. OneSync requires a compatible local dictionary.

```toml
bind = "127.0.0.1:30120"
resources_dir = "resources"
local_game = true
local_onesync = true
local_onesync_big = true
local_onesync_extended_ids = true
local_onesync_population = false
onesync_dictionary = "onesync-dictionary.bin"
```

Use a signed FiveM Legacy client and enter `connect 127.0.0.1:30120`
in F8. The example player model is `walter`. The client mount replaces
spaces with underscores because the client rejected an unescaped space
in a resource URI. The server keeps the original name for lifecycle
commands. Avoid a second resource with the normalized name.

## Trusted Lua resources

Use Preview 10 or rebuild both the bridge and host. Preview 8 only supports
client assets. In the top level of the local TOML configuration above,
opt in by exact resource name. Only list code you trust to run under your
Windows account. The worker uses CfxLua and does not apply the Rust
Lua VM's instruction and memory limits.

```toml
escrow_lua_resources = ["require", "ox_lib", "tuff-hud"]
node_executable = 'D:\MyServer\node.exe'
```

Install cfxlua-require under the directory name `require` for direct
file imports. Keep the HUD's original manifest and hidden marker.
Use this order in the private CFG and launch with
`--cfx-escrow server.toml +exec server.cfg`.

```cfg
ensure require
ensure ox_lib
ensure tuff-hud
```

Cfx loads the selected shared and server Lua scripts and runs their
timers. The Rust host retains JavaScript execution for unprotected
dependencies. A Rust Lua resource can synchronously call a worker
export such as `exports['tuff-hud']:GetStress(1)`. The bridge carries
MessagePack values. There is no callback forwarding, full player
registry synchronization or general gameplay event delivery to CfxLua.

Reproduce with a licensed local package and a dependency directory
containing `cfxlua-require` and `ox_lib`. The verifier stages copies.

```powershell
python -B tools/verify_escrow.py $artifact $binary 'D:\MyResources\tuff-hud' --dictionary .\onesync-dictionary.bin --hud-dependencies 'D:\MyResources' 'D:\MyServer\node.exe'
```

With component sets 38781 and 38790, tuff-hud 2.1.0, ox_lib 3.43.2
and cfxlua-require 1.0.2, both native and Rust callers obtained a
number from the encrypted server export before and after a HUD restart.
Both returned three arguments for a four-argument echo ending in nil,
preserving the interior nil. The [fixtures](../tests/fixtures/escrow_lua)
also checked shared initialization before server code, a timer, restricted
convars and rejection of a broken script. The HUD excludes its shared
Lua from encryption. Live HUD behavior remains unverified.

### Encrypted shared Lua

On Windows 38781 the licensed RoadPhone Pro 2.9.4 test copy retained
its marker and original shared declarations, including six encrypted
Lua files. The temporary xsound manifest declared config.lua once as
a shared script because staging rejected its duplicate client and server
declarations. The full phone then failed staging with the import
`@mysql-async/lib/MySQL.lua` unavailable.

For the isolated check, omit the phone's client and server script lists
and exports in a temporary copy. Keep the shared list and start require,
ox_lib and xsound first. A server probe checked server context, the
Config table and at least seven shared metadata entries. A separate Rust
Lua caller received true from the probe export. This checks startup of
the shared set. Individual script effects, database access and gameplay
remain unverified. The original packages were left untouched.

## Boundaries and failure behavior

* All game endpoints must be loopback. LAN admission stays disabled.
  Public listing, registration and automatic dashboard startup are
  skipped. External Cfx authentication still requires network access.
* The private key reaches the verified worker on an anonymous pipe.
  The Rust script registry and startup command replay never receive it.
  `info.json` includes the Cfx-generated public `sv_licenseKeyToken`
  when the original component marks it as server info. The registration
  key remains private.
* Packages require a local `fxmanifest.lua`. Server and shared Lua
  require explicit opt-in. Imports must name Lua files from active
  worker dependencies. Custom file sets, protected providers and
  protected non-Lua server scripts are unsupported. Each staged asset and
  returned file is limited to 64 MiB. Input packages are limited to
  512 MiB. Staging refuses linked files, private markers in public
  file lists, nonlocal paths and duplicate stream names.
* A failed package stays stopped. A missing or unverified component
  set, failed license bootstrap or dead worker prevents continued play.
  The default Rust launch and the two passive component modes continue
  to reject protected resources. The worker does not replace the game
  transport or publish the authenticated package as a plain Rust archive.
* The Cfx component set and the compiled bridge run as local native
  code. Use trusted inputs and keep the artifact and temporary
  directories private. The worker isolates process faults. It has the
  same Windows account privileges as the Rust host.

## Reproduce the checks

The [local verifier](../tools/verify_escrow.py) builds a temporary
server-data directory with one executable, the unmodified component
files, a private resource copy, two invalid controls and the
[client fixture](../tests/fixtures/escrow_ped). It prompts without
echo if the environment variable is absent. It never writes the key
to its server configuration. The port is selected locally.

```powershell
$binary = 'C:\Cfx\38781\fxserver-rust.exe'
$ped = 'D:\MyResources\fat cop ped'
python -B tools/verify_escrow.py $artifact $binary $ped
python -B tools/verify_escrow.py $artifact $binary $ped --dictionary .\onesync-dictionary.bin --reconnect
```

The first command checks startup, rejection of both invalid markers,
a missing authentication ticket, anonymous HTTP access, stop, restart
and cleanup. The second requires a signed client. Connect when prompted,
disconnect on request and connect again after the resource restarts.
Use `--client` for one connection. Only run this fixture in a test
session. It temporarily changes the local player model and creates a
local clone.

The twelve reported bits check player readiness, model registration,
validity, ped type, loading, nonempty bounds, player model identity,
visibility with a drawable, clone identity, clone visibility with a
drawable, clone deletion and restoration of the original player model.
Only the bit string crosses the test event. The server report alone
cannot prove a client ran the fixture. The local measurements also
checked the matching client log and script error count.

## Resource worker

The [Rust loader](../src/components/windows.rs) verifies the artifact
and the worker verifies the extra `citizen` tree before the parent
sends the key. The loader selects 19 initializers and defers
`citizen:server:impl` until the native creation event is in progress.
The [adapter](../src/components/escrow.cpp) supplies the console, client
registry and the game interface required by those services. Its
transport refuses to run a game loop, bind UDP or send game traffic.

In the pinned [event implementation](../vendor/cfx-event/EventCore.h)
listeners run by priority. The worker activates the deferred component
at priority 1, after the position of the
[stock game constructor](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/GameServer.cpp#L1357).
A listener at 2 keeps the later resource setup in the same dispatch.
Startup checks the adapter identity, the presence of the original
resource manager and licensing service, the completion of initial
configuration and the registered client methods. This depends on
specific builds and dispatch order. Revalidate it before adding builds.

Rust evaluates the manifest under the existing limits and stages the
declared inputs in a private directory. The original Cfx resource
manager must load and start the resource. Signed admission uses its
registered `initConnect` handler. A protected download needs a live
session and a matching file from the original `getConfiguration`
response. The worker runs the Cfx file filter before returning bytes.
Stopping the resource revokes the file grants. Disconnecting releases
the Cfx client. The Rust host closes its listeners if the worker exits.

## Preview 8 client asset results

Local Windows x64, 2026-12-13. Both component sets ran with the same
Rust host and a valid entitlement for the unchanged `fat cop ped`
directory. The example uses a GTA V Legacy build 3889 client and
OneSync. No registration key, vendor binaries or purchased resources
are included in the repository.

| Check | 38781 components | 38790 components |
| --- | --- | --- |
| Authorized package in the active set | Started | Started |
| Invalid marker with and without `/assetpacks` | Both rejected | Both rejected |
| Missing client ticket and anonymous configuration | Rejected | Rejected |
| Anonymous archive, stream file and marker | 403 for all three | 403 for all three |
| Stop and restart under the original directory name | Passed | Passed |
| Live signed session with the supplied player model | 12/12 | 12/12 |
| Signed reconnect on the same host after restart | 12/12 | Not measured |

The matching client and server reports had no fixture script errors.
A separate cold-cache client loaded the model. Two rapid reconnects
on that secondary client failed game-session authentication before
Rust admission. The successful reconnect used the primary client.
No unentitled account was tested. A malformed marker tests a different
failure path. The fixture establishes client delivery and player-model
use. A separate direct `CreatePed` call with this model raised a client
native exception on build 3889. It is outside the twelve delivery checks.

In an additional 38781 launch with only `+exec server.cfg`, the parent
owned both TCP and UDP and the package passed the same startup,
denial and restart controls. The isolated binary directory contained
only the Rust executable and component data. Normal exit returned 0
and left no worker scratch directory. Terminating the worker in a
separate test stopped the host with a nonzero exit.

Debug and release test suites each passed 421 tests with 67 ignored,
both with the bridge embedded and in a default build. The component
dependency test and two passive launch tests also passed separately
for both artifacts in each profile (12 runs). Formatting, locked
Clippy checks, six comparator tests and the native inventory passed.
The local Lua smoke launch emitted 69 fixture lines. This run did not
repeat the stock game-server comparison.
