# txAdmin

[Monitor results](resource-host-comparison.md#portable-txadmin) from the Windows 38781 runs on December 13, 2026.

## Portable Windows preview

Place Preview 13's single `FXServer.exe` in a new private writable folder
on Windows 11 x64. Double-click it for txAdmin. Setup creates editable
files alongside it and downloads verified dependencies on first use.
Keep the generated folders for future launches. Run one mode at a time.
The panel and game listeners use loopback. Keep the installation, txData
and any database configuration private. Only run trusted resources.

| Launch | Result |
| --- | --- |
| `FXServer.exe --setup` | Prepares the base files without starting a service. |
| `FXServer.exe +exec server.cfg` | Uses server.cfg and resources in the current directory. |
| `FXServer.exe` | Opens dashboard setup on http://127.0.0.1:40120. |
| `FXServer.exe +set txAdminPort 40121` | Uses a different loopback dashboard port. |

### Console channels

The interactive terminal and the txAdmin game process label each line.
The label uses a 20-character field and a stable channel color following
the Windows 38781 console layout. Long labels show their first 20 characters.

```text
[       script:garage] Ready
[           resources] Started resource garage
[     script:dispatch] Dispatch online
[       fxserver-rust] HTTP status listening on http://127.0.0.1:30120 (2 resources discovered)
```

Lua `print` and Node console messages support `^0` through `^9` colors.
Use `^7` to reset. Set the `NO_COLOR` environment variable before launching
to keep the labels without ANSI colors. Redirected standalone output,
Lua console listeners and `GetConsoleBuffer()` retain their raw messages.
The dashboard's own messages and external runtime diagnostics may use
their own formatting.

### Load configuration from a resource

In the active profile's `server.cfg`, use the resource name without its
category folders. Review the files first. These commands run with server
permissions, including any grants to `builtin.everyone`.

```cfg
exec @vMenu.Enhanced/config/permissions.cfg
exec @vMenu.Enhanced/config/configuration.cfg
```

The resource must have a discoverable manifest. Its scripts do not need
to be running. Quote the whole path if it contains spaces. Nested
`exec @resource/path` commands run in order with the usual CFG limits.
The file must stay inside the named resource. This applies to startup
CFGs and command-line `+exec`.

An isolated Windows profile with the original vMenu.Enhanced manifest
and both CFGs under `resources/[scripts]` passed 83 Lua `GetConvar` checks
and 10 `IsPrincipalAceAllowed` checks before starting the menu. Running
the menu itself still requires its managed server runtime.

### Automatic Asset Escrow

Put `sv_licenseKey` in the private CFG executed by the active txAdmin
profile. Start or restart the game in the dashboard. The managed Rust
child authenticates with Cfx before loading resources. No Escrow flag
or second launcher is needed. See [trusted Lua and key handling](asset-escrow.md#portable-release).

For a separate data folder, open a terminal there and supply the full
executable path. In PowerShell use `& "C:\FX Server\FXServer.exe" +exec server.cfg`.
The installation directory owns the runtime files. The current directory
owns the game data. With no TOML the package supplies the game, voice,
OneSync, pinned Node and monitor defaults. An existing server.toml keeps
its custom paths and limits. Explicit OneSync CFG settings take effect.
The private MySQL connection string selects the reviewed OxMySQL build.

For Ox Core 1.5.14 see the [MariaDB setup](ox-core.md).

### Single executable build and verification

Build the [Escrow bridge](asset-escrow.md#build-and-run) first and set
`CFX_ESCROW_BRIDGE` to its path. From the repository root run

```powershell
.\tools\package-windows.ps1 -SingleFile -Destination D:\Builds\Preview9
```

Distribute only the top-level `FXServer.exe`. The package subdirectory
contains build inputs. The launcher links the MSVC runtime statically.
The embedded Rust Escrow host uses the shared runtime provided with
the verified Cfx components. No separate
setup program or Rust toolchain is required on the target machine. WMIC
installation is optional via `FXServer.exe --install-wmic` for process
statistics and can require administrator approval.

In Preview 9, the default launch in a fresh folder served
txAdmin on 40120 and installed a byte-identical Rust game child. The
test stopped at the dashboard setup page. In a separate fresh folder,
two standalone launches served eight resources on 30120. The second
preserved a changed hostname, restored a missing example script and
needed no downloads.

### Why txAdmin downloads FXServer

The dashboard uses the official Windows build 38781 to host txAdmin 8.1.2.
On first use in a fresh installation the launcher verifies the archive,
installs it in txRuntime and renames the original executable to txAdmin.exe.
Since Preview 11, txAdmin launches the embedded shared-CRT Rust game
host as `txRuntime/FXServer.exe`. Its worker reuses the verified Cfx
components there. The dashboard and worker have separate roles.
Keep txRuntime in place to reuse the installation. A fresh installation in
another folder downloads it again. Choose `FXServer.exe +exec server.cfg` to skip the dashboard and
its Windows server archive. Both paths use the pinned base resources,
OneSync dictionary and Node 26.14.0. First use needs internet access.

The launcher verifies the stock client scripts, NUI and chat files against
a combined SHA-256 and prepares a separate txRuntime/rust-resources folder.
In a dashboard profile use `set resources_useSystemChat 1` before
`ensure chat` to select the official system chat. The monitor supplies
notification handlers and the in-game menu. Persistent ban and whitelist
enforcement are separate from menu authentication.

### In-game menu on the Aurum branch

Start through the dashboard with the in-game menu enabled. Use `/tx` or
`/txadmin` in chat, or `tx` in the FiveM console. A dashboard browser login
alone does not identify a game client. The server requires signed admission
(`sv_lan false`, `CFX_SERVER_ID` and `CFX_TICKET_PUBLIC_KEY`) and a provider
identity linked to an admin in txAdmin. See the [ticket setup](server-audit-comparisons.md).
The default IP-only LAN session cannot open the menu.

The system monitor passes server-owned identifiers to the loopback
`/auth/self` endpoint. Only the account name and permissions reach the
client. The monitor clears access on disconnect or an admin list update.
The WebPipe bridge permits player lookup, messages, warnings, kicks, bans,
notes, whitelisting and action revocation. It constructs its own headers.

With the legacy ZIP, run `portable-setup.exe dashboard-resources`
to prepare the resources without launching the dashboard. The installer
keeps the previous recognized monitor in `txRuntime/monitor-before-menu`.
Restart the game server to load the updated binary and resource.

The isolated startup check used the build 38781 scripts and a loopback
dashboard fixture. The advertised SHA-1 matched the downloaded monitor
archive. It included 19 client scripts and the NUI HTML, JS and CSS.
The server scripts checked and the fixture token were absent. With a
simulated account and captured client events, the shipped handlers denied
healing before login, allowed it with `players.heal`, denied waypoint
teleportation and revoked access on an admin update and disconnect.
These checks do not establish a real signed login, in-game rendering or
the effects of admin actions on live entities.

On 2026-12-13 the portable update passed a clean installation, migration
and repeat verification. A locally changed server script stopped migration
and remained intact. After a dashboard restart the Aurum server on 30120
listed 87 resources including monitor. Its 1,433,600-byte monitor archive
passed the same download checks. No signed player was available.

### Preview 6 verification

An isolated Windows installation used a new test administrator and the
official txAdmin 8.1.2 dashboard. The authenticated Resources page included
the fixture name and version. Stop, start, restart, refresh and broadcast
requests were accepted. The Rust child was stopped, started and restarted
from the panel and returned to ONLINE. HTTP heartbeat statistics contained
the encrypted dashboard envelope. The test stopped the game child before
closing the private dashboard process tree. A stdin quit alone did not
terminate the headless dashboard.

A GTA V Legacy 3889 client completed a JS deferral and mounted eight
packages. The panel reported one player. The client sent 37 and received
38, read replicated player state 41 and the server context version 8.1.2,
and acknowledged an announcement containing a semicolon. Kick-all
triggered playerDropped and the client received the panel's reason.
This checked delivery to client Lua. Visual rendering, authenticated
in-game controls and simultaneous signed players remain unverified.

An independent stock 38781 session recorded a JS deferral, joining, a
network ping, state acknowledgement, an active player ped and a drop.
The two tests used different probes. There is no paired live parity count.

For the reproducible local checks, run the following from the source tree.

```powershell
cargo test --locked monitor_reports
cargo test --locked --bin fxserver-rust -- portable txadmin
python -B tools/check_server_setup.py 'C:\FX Server'
```

The first test uses a private loopback HTTP listener. It verifies the
intercom token stays out of scripts, resource states arrive, scripts
cannot issue panel events, escaped semicolons survive and status replies
exclude unexpected fields. The final check uses an initialized preset.
It verifies Freeroam, six downloadable resource archives, UDP status,
32 pending admissions, refusal of the next slot and a clean quit.

### Aurum Resources page

On 2026-12-13 the existing txAdmin 8.1.2 dashboard on loopback port 40120
launched the updated Rust child on port 30120 with the server-only monitor.
The child discovered 74 resources and reported 58 active resources.
Opening the authenticated Resources page twice sent two
`txaReportResources` commands. The page showed entries with versions for
`es_extended`, `ox_lib`, `oxmysql` and `sd-phone`. The console slice starting
before the first open contained zero errors, warnings and stderr lines.
No players were connected during this check.

The folder and color update at `5adadd7` was verified on the same dashboard
with 58 active resources. Both visits to the Resources page issued
`txaReportResources` and showed ten directory groups plus `root`, including
`[core]`, `[aurum_addons]/[ox]` and `[cfx-default]/[gameplay]`. The startup
and both page visits produced zero errors, warnings or stderr lines.

The Live Console displayed green, yellow and cyan output from the running
resources. Rust renders FiveM caret colors as ANSI in txAdmin mode, resets
the terminal at each line boundary, and retains the original Lua bytes in
`GetConsoleBuffer`. An isolated Node resource also verified ANSI output
from JavaScript and compiled TypeScript with empty stderr.
The optional Node stock bridge fixture reproduced the same callback log
ordering difference in three runs each on the previous and updated releases.

### PR 1 regression checks

The Windows review on Node 26.14.0 reproduced the missing diagnostics and
the early Lua `ping` record. The corrected host sends buffered records
before Lua dispatch and drains unsent records on failure. All 66 bridge
records matched the unchanged fixture in order. A failing startup resource
logged its warning and error once each before the exception.

With `NODE_EXECUTABLE` set to the absolute Node path, run
`cargo test --locked node_resource_ -- --ignored --test-threads=1`.
Run `cargo test --locked menu_preserves_pending_replies` for the monitor.
The simulated dashboard completes requests on both sides of a successful
authentication refresh, rejects the fifth concurrent request, and returns
403 to pending requests after failed authentication. Disconnects and
admin-list resets discard stale results. This test uses the shipped Lua
handlers with a simulated account, without a signed game session.

### Windows Aurum recovery after reinstall

On 2026-12-13, an older Windows portable build in `D:\WORK\server-rust`
rejected Aurum's installed ox_lib server modules and emitted a Node
experimental warning. The clean reinstall also started the example
profile until txAdmin was pointed back to the existing Aurum data folder.

Replacing the root executables, portable setup, and txAdmin's Rust child
with the current build restored the existing Aurum profile. OxMySQL
connected, ESX initialized, and sd-phone reported ready. The child reached
ONLINE with 60 active resources and zero players. Two authenticated
Resources visits showed 16 groups and sent two `txaReportResources`
commands. The measured startup and both visits recorded zero errors,
warnings, and child stderr lines.

### First Aurum start from the published Windows ZIP

On 2026-12-13, the published `v0.1.0-preview.7-aurum.1` ZIP was downloaded
and verified against its SHA-256 digest before extraction into an empty
directory. The packaged launcher installed its own stock txAdmin 8.1.2
host. An isolated profile used a copy of the enabled Aurum resources
and a separate MariaDB 13.0.2 instance seeded with the schema and selected
reference data. The dashboard and game ports were both different from the
running Windows installation.

The first txAdmin start reached ONLINE with 60 active resources. Two
authenticated Resources visits sent two reports and showed 22 groups,
including `root`, `[core]`, `[aurum_addons]/[ox]`, and
`[aurum_addons]/[sd]`. The browser received ANSI colors from the real
resource output, displayed the colored lines, and logged zero errors or
warnings.

The Rust child logged zero errors and one watchdog warning for a
45,039 ms stall during the first startup. The txAdmin host logged two
health-check timeouts, one Breakpad registration diagnostic, and a
fallback for the isolated profile name. The host stderr file was empty.
The same child stayed online through both successful Resources visits.

### Ubuntu virtual machine verification

On 2026-12-13, the `FxServer-Rust` VirtualBox guest ran Ubuntu 26.04.1 LTS
on x86-64 with Rust 1.100.1. Install `build-essential`, `pkg-config` and
`libssl-dev` on a fresh Ubuntu server before building the Rust host.

Revision `90c14fd` passed formatting, Clippy, 380 tests in each profile,
the loopback txAdmin intercom test, and the Lua startup smoke. The VM ran
the test suites with `RUST_TEST_THREADS=2` after a watchdog timeout during
the initial parallel release run. The updated ENet fixture compares the
unmarked result against the live loss sample. The Linux server started
with WMIC absent. A separate release startup returned HTTP 200 from
`/info.json` and `/dynamic.json`, reported zero players, logged zero errors
and warnings, and exited cleanly on `quit`.

### Live txAdmin on Ubuntu

On 2026-12-13, the same Ubuntu VM ran the official Linux FXServer build
38781 and its txAdmin 8.1.2 dashboard with a Rust child built from
`33ead65`. The isolated artifact retained the stock host and used a
loader dispatcher to launch the Rust executable for the `+exec` child.
The host bound to guest loopback and a VirtualBox NAT rule exposed the
test dashboard through a relay at host loopback port 41420.

The authenticated Resources page issued `txaReportResources` on both
visits. It displayed `root_probe` under `root`, `group_probe` under
`[base]`, and `nested_probe` under `[addons]/[nested]`. The Live Console
rendered green, yellow, and cyan from the fixtures. Browser traffic
contained the corresponding ANSI sequences and the browser emitted no
errors or warnings.

The host, Rust child, and relay logs contained zero errors and warnings
from startup through both visits, and the host stderr file was empty.
The dashboard remained ONLINE with the three fixtures and monitor
running and zero players connected.

### Live Aurum resources on Ubuntu

On 2026-12-13, an isolated profile on the same VM ran the enabled Aurum
resource configuration under txAdmin 8.1.2 with Rust revision `33ead65`.
The guest used Node 26.14.0 and MariaDB 11.8.6. The database was initialized
with the Aurum schema and selected reference rows. Foreign-key names were
regenerated for the older MariaDB version. Player data and production
credentials were excluded. The profile kept the Asset Escrow maps stopped.

The first launch failed to initialize OxMySQL in the generic Node host.
Enabling `local_oxmysql` with the reviewed digest and setting the same
ESX JSON size limit as the Windows profile resolved the startup failures.
The clean txAdmin restart reached ONLINE with 60 active resources and zero
players. OxMySQL connected, ESX initialized, and sd-phone reported ready.

Both authenticated visits to Resources triggered `txaReportResources` and
showed the same 20 named folder groups, including `[core]`,
`[aurum_addons]/[ox]`, and `[aurum_addons]/[sd]`. The Live Console
rendered colored output from ESX, ox_inventory, and SD resources. The clean
startup and both page visits produced zero errors, warnings, or child
stderr lines. The browser also logged zero errors and warnings.

### ESX with ox_lib in Preview 5

Use the original [ox_lib 3.43.2 release](https://github.com/overextended/ox/releases/tag/v3.43.2).
Extract both folders as `resources/cfxlua-require` and `resources/ox_lib`.
Keep the original names. The bundled manifest declares `provide 'require'`,
so starting ox_lib starts its dependency automatically. If you already
renamed the folder to `require`, keep that single copy.
Keep ox_lib/dist/dummy.js, dist/server and resource/db.sql unchanged.
Back up the resource-local ox.db and sidecars with the server stopped.
Keep the pinned OxMySQL build and a local development database.
After setting the endpoints, credentials and permissions below, use this
order for the tested ESX stack.

```cfg
setr inventory:framework esx
ensure oxmysql
ensure ox_lib
ensure esx_lib
ensure es_extended
ensure ox_inventory
```

The server checks the compiled ES modules and SQL schema before launching
the dedicated Node host. This profile covers startup, Lua exports and
SQLite reads. It has no general ES module loader for arbitrary resources.
The optional ox user system, bans, framework-driven character migrations,
remote classes and the full set of client events remain unverified.
The Node view of resource state and convars is limited. Review upstream
security advisories separately before use. Keep the profile on loopback.

For a reproducible check, use MySQL 8.4.13, OxMySQL 2.14.4, require 1.0.2,
ESX 1.16.3 and Ox Inventory 2.48.2. Import the ESX schema and add the
inventory tables described below. Restart after ESX migrations. In a
dependent server script, check the following and run
`MySQL.scalar.await('SELECT 40 + 2')` inside `MySQL.ready`.

```lua
assert(exports.ox_lib:dbFindOne('SELECT 41 + 1 AS answer').answer == 42)
assert(exports.es_extended:getSharedObject())
```

Preview 5 passed three separate startup checks with the original folder
names. Starting ox_lib alone, explicitly starting require first and
explicitly starting cfxlua-require first all reported both names as
started, returned version 1.0.2 and loaded init.lua through the alias.
A consumer loaded @ox_lib/init.lua and read 42 from SQLite in all three runs.

A local Windows run returned 42 from SQLite and MySQL, with ox_lib,
es_extended and ox_inventory started. The packaged dashboard reported ONLINE, loaded 218 items and reused
txRuntime without a download. ESX reported its direct export fallback.
The ox_lib advisory used defaults for four settings including
sv_filterRequestControl, which was 2 in Lua but reported as 0 in Node.
A modified server module failed the digest check. A console txaEvent for serverShuttingDown delivered the JSON
message to a Lua listener. This bridge forwards known event names and
does not implement the full stock administration actions. No real player
or protected pack was part of this test.

### Live Node and ESX follow-up

With the same 3.43.2 release and its original folder names, the updated
JavaScript host read sv_filterRequestControl as 2. A private database
connection string returned the probe's fallback. A JS consumer called
the OxMySQL scalar export with a callback and received 42 from MySQL
8.4.13. The Lua ox_lib SQLite read also returned 42. The ESX users table
had the uuid column after migration.

A loopback initConnect probe passed the deferral sequence with OneSync
on and the ESX identifier set to ip for an isolated local test. The ox_lib
user table had one entry after admission. The default license identifier
requires a real identity. Keep the development override out of public
profiles. This check covered HTTP admission only.

### Single-player Aurum admission on Windows

On 2026-12-13 the local Aurum profile failed in ESX identity.lua for
temporary IDs 65536 and 65537. LAN admission supplied only the peer IP.
Stopping aurum_anticheat did not resolve the missing license.

For this single-player profile both endpoints bind to 127.0.0.1. In its
external server.cfg, place `setr esx:identifier "ip"` after
`exec config/convars.cfg` and before `exec config/resources.cfg`.
The external aurum_admin resource also required a license for its ban
query. Its local key function keeps a license when present and otherwise
accepts only `ip:127.0.0.1` when sv_lan is true and esx:identifier is ip.
The database check still runs. All loopback users share this identity.
Remove the override before using this data directory for signed or shared
play. IP records are separate from license records.

After restarting in txAdmin, wait for ESX and OxMySQL initialization.
An early request failed the database readiness check. With 60 resources
running, including aurum_admin and aurum_anticheat, two POST requests to
`/client` with method initConnect, protocol 12, gameName gta5, gameBuild
3889, a test name and distinct numeric GUIDs each returned three deferral
messages and a connection token. No in-game spawn or stock comparison
was tested. These changes are local to the external profile and resource.

### Aurum map and clothing delivery on Windows

On 2026-12-13 the external SLBK11_MissionRow manifest was corrected to
load `client/main.lua`. Both paletopd declarations now reference
`stream/interiorproxies.meta`. The external startup list enables the
existing groups [mlo], [border], [vegetation], [vehicles] and [clothes].
There is no [clothing] directory in this profile.

The Rust server accepts up to 16,384 stream files per resource. The
archive limit remains 4,096. Map layouts (.ymap) and map manifests (.ymf)
are streamed and older indexes missing these files are rebuilt.

Two isolated runs (cold and cached) and the restarted txAdmin server on
port 30120 returned these counts through getConfiguration.

| Resource | Stream files |
| --- | ---: |
| SLBK11_MissionRow | 48 |
| paletopd | 29 |
| zpack_01 | 6,233 |
| zpack_02 | 9,016 |
| zpack_03 | 6,781 |

After initConnect, send the session token in X-CitizenFX-Token for
getConfiguration and /files requests. For each run, 26 downloads matched
the advertised SHA-1 hashes. These covered all five resource.rpf archives,
five layouts and one map manifest per MLO, and the first, 4,097th and last
stream entry per clothing pack. Both map archives contained the corrected
source file bytes. The live server reported 87 resources. The initial
isolated pack build and the full server restart each logged a watchdog
warning around 45 seconds. A request before OxMySQL initialization failed
and admission succeeded after startup. In-game rendering and stock parity
were not tested.

### FiveM visual checks for Aurum

On 2026-12-13 an isolated loopback instance used the deployed Windows
binary from e9ee88d and the original Aurum stream directory. It loaded
SLBK11_MissionRow, paletopd, zaidersu_clothing_meta, zpack_01 through
zpack_03, zpack_gov and zpack_repl with a temporary client probe.
This excluded ESX, saved characters and the clothing menu.

On GTA V Legacy 3889, the Mission Row lobby at (440.84, -983.14, 30.69)
and Paleto reception at (-447.25, 6013.15, 31.72) had visible walls,
desks, lighting and furnishings. GetInteriorAtCoords and
GetInteriorFromEntity agreed (137473 and 273665 respectively).
IsInteriorReady and HasCollisionLoadedAroundEntity succeeded at both
points. Client cache entries matched the server hashes for the custom
slb2k11_shell2 and v_47_sahp_shell models, both YTYPs, the police
collision files, MRPD_SmokerBalkon.ymap and paleto_mlo.ymap.

On local male and female freemode peds, select component 11, texture 0
with SetPedCollectionComponentVariation. Check the collection name and
local index after preloading. The 3889 client reported all six expected
pairs and cached all twelve matching YDD and YTD hashes.

| Pack | Male collection and local index | Female collection and local index |
| --- | --- | --- |
| zpack_01 | zaidersu_m_001 / 41 | zaidersu_f_001 / 125 |
| zpack_02 | zaidersu_m_002 / 0 | zaidersu_f_002 / 0 |
| zpack_03 | zaidersu_m_002 / 119 | zaidersu_f_002 / 120 |

With the Aurum content setting of 3258 and executable 3889, both interiors
again rendered with the same IDs and collision checks. The Mission Row
shell and both Paleto shells reported loaded at their respective sites.
All six collection checks passed again. Three additional female tops
(zaidersu_f_001 / 146, zaidersu_f_002 / 76 and 235) also preloaded and
returned the requested collection, local index and texture on 3258.

Visible fit issues remain. With torso component 3 set to 15, the open
male shirt at index 119 exposed part of the upper arm through a sleeve.
Female index 125 showed substantial torso clipping on both runs. The
lower part of index 120 overlapped the default jeans on 3889. The 3258
test used female undershirt 14 and legs 15. All three additional outfits
showed body clipping in this combination. The tests did not establish
which torso and leg combinations the pack expects. They cover two
interior viewpoints and nine distinct garments, not every room, garment
or texture variant.

### External server data in Preview 3

Use a separate copy of trusted server data. Back up the database before
starting framework code. In txAdmin select the folder containing server.cfg
and resources. Both endpoints must use 127.0.0.1 and the same free port.
The dashboard rejects wildcard addresses before launching the server.
With no server.toml in that folder, the packaged child supplies local game,
voice, the OneSync dictionary and a server-only monitor from the release.
Select OneSync in txAdmin. Explicit off disables OneSync. The default is
legacy for up to 55 slots. Larger profiles use big mode when enabled.
An existing server.toml keeps control of the transport and resource paths.

The dashboard launcher downloads the pinned Windows x64 Node 26.14.0
executable and verifies its SHA-256 before launch. The child uses this
runtime unless TOML specifies another. Only run trusted resources.
[Node API limits](node-runtime.md) still apply. Use the reviewed
[OxMySQL 2.14.4 release](local-mysql.md) and a local database.
Set mysql_connection_string in a private CFG before starting oxmysql.
Use a dedicated account. Never publish the CFG. Start oxmysql and ox_lib
before dependent ESX scripts and inventory. Install each framework's schema
and dependencies separately. The package does not include them.

Unencrypted resources with the /assetpacks dependency can enter the normal
resource pipeline. Protected .fxap resources require Cfx entitlement
support and cannot be loaded by this preview.

### External profile verification

A separate directory with spaces, server.cfg and resources, without a TOML
file, ran under txAdmin 8.1.2 on Windows. The test used matching loopback
endpoints on 30197, 32 slots, legacy OneSync, sv_filterRequestControl 2
and inventory:framework esx. Import es_extended.sql in a disposable local
MySQL 8.4.13 database and install the vehicle and license schemas needed by
the inventory bridge. The test used minimal owned_vehicles and licenses
tables and restarted after ESX migrations. The test CFG allowed command.add_ace
for the trusted ox_lib and es_extended resources before they started.
Review those permissions for your own installation. The launcher grants none.

Start oxmysql 2.14.4, ox_lib 3.36.4, esx_lib, es_extended 1.16.3 and
ox_inventory 2.48.2. The test added a JavaScript log marker at dist/dummy.js
to ox_lib to exercise the older manifest pattern. A separate resource with
/onesync and /assetpacks dependencies loaded a JS marker and a Lua probe.
The probe read the ESX shared object, checked the filter value and verified
that the connection string was private. SELECT 40 + 2 returned 42 with
both URL and semicolon CFG formats. After schema setup and restart the
unemployed job and water item exports returned tables. ESX initialized,
inventory reported 218 items and txAdmin reported ONLINE. ESX used its
direct export fallback for inventory. Node reported an experimental network
permission warning. No original private server pack or game client was used.

### Earlier previews

Preview 2 replaces the PowerShell launch scripts with a Rust executable.
If preview 1 fails with `UnauthorizedAccess` while loading `setup-server.ps1`,
extract the new ZIP into a separate directory and use the new launchers.
Keep existing resources and configuration backed up. No execution policy
change is needed. The bootstrap uses the Windows copies of curl.exe and
tar.exe, checks the pinned downloads and keeps existing resource files.
The source build and packaging commands below are for maintainers.

The Windows regression test ran both releases with the process environment
`PSExecutionPolicyPreference=Restricted`. Preview 1 returned
`UnauthorizedAccess`. Preview 2 started twice from an extracted path with
spaces and reused the installed files on restart. The dashboard returned
HTTP 200 and host status reported ONLINE with 32 slots. A separate copy
preserved an edited spawnmanager script and rejected a corrupt dictionary
without overwriting it. The ZIP contains no PowerShell scripts.

Extract the entire release into a new writable directory. Run either
`run.cmd` for direct play or `txAdmin.cmd` for the dashboard. The latter
downloads the pinned stock Windows 38781 artifact once and checks its SHA-256
before extraction. Its unmodified host launches as `txRuntime/txAdmin.exe`.
The managed child at `txRuntime/FXServer.exe` is a copy of the Rust executable.
The host runs locally on [port 40120](http://127.0.0.1:40120). Use the PIN
from the console to create the first administrator, then start the server.
Keep the generated `txData` directory private. See the [launcher guide](../tools/portable/README.txt).

In child mode, the server reads the working directory's `server.toml` before
applying the command line and CFG. It preserves empty arguments and excludes
the intercom token from script convars. The server-only monitor starts from
TOML and sends a structured heartbeat every three seconds on descriptor 3.
The panel validates HTTP health separately. The monitor reports joins and
drops with numeric session IDs, names and empty identifier and hardware
token lists. Player administration, bans,
resource controls, in-game menus and HTTP intercom are not implemented.
On Windows, the launcher checks the standard WMIC installation before
starting txAdmin. If WMIC is missing, it downloads and verifies the
[Microsoft WMIC compatibility package](https://support.microsoft.com/en-us/servicing/os/windows/docs/2025/09/windows-management-instrumentation-command-line-wmic-removal-from-windows).
Windows may request administrator approval to install WMIC and register the
aliases used for process statistics. The dashboard can still start if
installation is declined or fails. Run `portable-setup.exe wmic` to retry the
installation independently.

On 2026-12-13, the installer downloaded and installed the pinned package on
Windows 11 Pro with WMIC absent. The installed `PROCESS` alias returned the
live Rust server's PID, parent PID and working set. The `OS` alias returned
the Windows caption, and a second run skipped the download and installation.

To package from a clean checkout, run PowerShell 7 with the MSVC Rust
toolchain and the x64 Visual Studio runtime redistributable installed.
Set `$crt` to the full path of the signed x64 Microsoft.VC143.CRT
vcruntime140.dll in the Visual Studio Redist directory. Build the
[Escrow bridge](asset-escrow.md#build-and-run) with `--bridge-only` and
set `$env:CFX_ESCROW_BRIDGE` to the printed DLL path before packaging.

```powershell
./tools/package-windows.ps1 -Destination "$env:TEMP/fx-build" -RuntimeDll $crt
```

For the December 12, 2026 Windows check, the extracted package started twice
from a path containing spaces using a free game port. The second launch
reused the downloaded data. With the original port settings and downloaded
assets, `python -B tools/check_server_setup.py PATH` checked Freeroam, status,
UDP discovery, 32 synthetic pending admissions, refusal of the 33rd and six
resource archive hashes. These are not 32 game clients.
The txAdmin 8.1.2 run used a disposable test administrator through the host's
environment configuration. Its authenticated host status reported ONLINE
with 32 slots. The dashboard returned HTTP 200 and the child binary matched
the extracted executable. Neither test credentials nor the downloaded
official artifact are packaged. A GTA V Legacy 3889 client mounted all six
client resources and started spawnmanager. Both the authenticated panel
status and the Rust status endpoint reported one player and returned to
zero after client shutdown and peer timeout. The same Rust child stayed
online beyond the 45-second boot timeout.

## Child lifecycle probe

Run from the checkout with Node.js and a trusted, unmodified Windows FXServer
38781 monitor directory. The probe executes its JavaScript entry point, so
only use a trusted installation. The VM context is not a security boundary.

```powershell
cargo build --locked
node --test tests/txadmin.test.mjs
node tools/txadmin.mjs target/debug/fxserver-rust.exe C:/FXServer/citizen/system_resources/monitor
```

The [launcher notes](native-compatibility.md#bundled-system-resources)
describe the dedicated stock monitor process. In the probe, Node supplies
the server identity and convars to the installed 8.1.2 entry point and
records module requests without loading their targets. The three checks
cover no mode, monitor mode (dashboard core), and server mode (heap reporter).

The installed monitor's `core/index.js` supplies the child argument suffix
`+set txAdminServerMode true +exec server.cfg`, the HTTP health contract,
and the host shutdown command. The probe uses this subset directly with a
temporary TOML file for an ephemeral IPv4 loopback listener. The child
environment excludes all `CFX_*` entries. A Lua resource
reads the child's actual mode convars. The probe requires HTTP 200 without
redirection, validates the client count and optional numeric slot limit,
and checks the CFG's generation-specific hostname. It writes
`quit "host shutting down"` to stdin and waits for exit code zero before
launching again from the same directory. A 15-second deadline per child
forces cleanup on stalls and fails the run.

On 2026-12-12 with Node 26.14.0 on Windows, all three module checks and
four Node tests passed. Two launches of the existing Rust debug executable
reported zero clients and 12 slots, distinct hostnames and clean exits.
The second launch followed the first child's exit.

This is a compatibility probe. It does not change Rust startup without a
CFG, start the actual txAdmin dashboard or child resource, or test IPC,
authenticated management, heap reports, crash recovery or a live stock
server. A successful run establishes no stock end-to-end parity count.
