# Runtime checks on Windows, 2026-12-12

[Follow-up comparisons](resource-host-comparison.md) from the Windows 38781 runs on December 13, 2026.

The main release binary used the code in `a08574d71`. Its SHA-256 was
`b6c0cf41fe5400bcdf5c83be6c7ab3736403964918b5f101434cf1db9b956c47`.
The [Node branch](https://github.com/Pandatean/FxServer-Rust/commit/56d1ebf1bf1fed173b1a5d7e5c04b47711314f10)
was tested separately. The [live OneSync comparison](onesync-scope.md#live-comparison-on-2026-12-12)
uses the same main binary.

See the [integrated follow-up](#integrated-runtime-follow-up) for the later fixes and remaining limitations. The first two sections describe the baseline.

## Host execution

Compile the [C# starter](mono-runtime.md) against each reference. The
classic and v2 references from the installed 38435 server matched the
corresponding files in the [pinned 38781 artifact](native-compatibility.md)
by SHA-256. For v2 use `v2/ref/CitizenFX.Core.dll` and add
`mono_rt2 'yes'` to the manifest. Check for the constructor output
`managed-start` independently of the resource status.

| Runtime | Classic DLL | v2 DLL | Local JS startup | CommonJS path import |
| --- | --- | --- | --- | --- |
| FXServer 38781 | Constructor ran | Loader skipped the DLL after the 2026-06-30 cutoff | Ran | Returned example |
| FXServer 38435 | Constructor ran | Untested | Ran | Returned example |
| Rust main | Started without marker | Started without marker | Started without marker | No JS host |
| Node branch, host disabled | Stopped | Stopped | Stopped | Untested |
| Node branch, Node 26.14.0 enabled | Untested | Untested | Ran | Stopped with require undefined |

Stock 38781 still reported the resource started after the v2 loader
skipped the assembly. For Rust use a loopback listener on port zero.
Start a resource named `subject` with the DLL or JS script, then a Lua
observer that prints `GetResourceState('subject')`. Test the first JS
statement by itself, then test the module import separately. Stock ran
both statements in order. Supply an absolute `node_executable` path
for enabled Node runs.

```js
console.log('JS-MARKER', GetCurrentResourceName())
console.log('MODULE-MARKER', require('path').basename('folder/example'))
```

The [Node lifecycle test](https://github.com/Pandatean/FxServer-Rust/blob/56d1ebf1bf1fed173b1a5d7e5c04b47711314f10/docs/node-runtime.md)
passed in release mode, including restart, stop, tick failure and timeout.

## Actual framework startup

All seven targets returned `started` to an independent Lua observer on
main. Two of seven initial export probes passed. Script loading failures
can leave a partly initialized resource in that state.

| Target | Load errors in target | First export check | Other observations |
| --- | ---: | --- | --- |
| es_extended | 17 | getSharedObject returned a table | The earlier GetPlayerFromId type test returned false. See the corrected call below. esx_lib had five additional load errors. |
| qb-core | 7 | GetCoreObject returned a table without Functions | Missing joaat and unsupported backtick literals and compound assignment |
| qbx_core | 14 | Missing GetPlayersData | ox_lib failed. Compound assignment in modules/lib.lua also failed. |
| ox_lib | 10 | Missing hasLoaded | debug.getinfo unavailable at resource/init.lua line 12 |
| ox_inventory | 2 | Missing Items | Missing ox_lib hasLoaded and backtick syntax error at init.lua line 116 |
| oxmysql | 0 | Missing isReady | No running JavaScript provider or database query |
| pma-voice | 0 | getPlayersInRadioChannel(9999) returned a table | No JS mute command. No radio audio test in this run. |

Use the [pinned sources](../tools/framework_manifests.py) for ESX
(including esx_lib), QBCore, Qbox and pma-voice. Include the compiled
assets from [ox_lib](https://github.com/overextended/ox_lib/releases/download/v3.30.6/ox_lib.zip),
[ox_inventory](https://github.com/overextended/ox_inventory/releases/download/v2.48.2/ox_inventory.zip)
and [oxmysql](https://github.com/overextended/oxmysql/releases/download/v2.14.4/oxmysql.zip).
All seven manifest digests matched. Use one temporary directory per
target, port zero on loopback, local game and OneSync enabled, population
disabled, the reference dictionary, no CFX environment variables, and
`inventory:versioncheck` set to false. Only use trusted resources.

Start oxmysql before qb-core. Start oxmysql and esx_lib before es_extended.
Start oxmysql and ox_lib before qbx_core or ox_inventory. The other
three targets had no extra providers. Count the server's
`could not load script` lines by resource, excluding dependencies.
No database or player sessions were connected during the framework tests.

### Repeat after startup

Copy the [observer](../tests/fixtures/framework_exports/) to the temporary
resources directory. Set `audit_framework` to the exact target name, start
`framework_exports` last and wait for `FRAMEWORK|done` before issuing
`quit`. Capture output continuously or redirect it to a file. For example,
use these entries in a test configuration with the settings above.

```toml
start_resources = ["oxmysql", "qb-core", "framework_exports"]

[convars]
audit_framework = "qb-core"
"inventory:versioncheck" = "false"
```

The observer checks the target export immediately and after a 2,000 ms
Lua wait. It reports `pass` when the expected shape or readiness check
succeeds, `false` on a failed condition and `error` when the call raises.
The final marker means both samples are complete, even on failure.

All [nine runs](observations/2026-12-12/framework-exports.txt) completed.
On main the same two of seven first checks passed at both samples.
The original ESX function type check returned false twice. On the Node
branch both tested resources stayed stopped. This short interval cannot
establish eventual database readiness.

With the Node host enabled, pma-voice stopped at `server/mute.js:4`
because `RegisterCommand` was undefined. oxmysql stopped before JS
execution because its 1,749,105-byte `dist/build.js` exceeds the
1,048,576-byte per-file limit. Both failures precede database access.

## Integrated runtime follow-up

### Lua and host behavior

On Windows FXServer 38781 a function returned inside an exported table
had Lua type `table` and calling it returned 42. A type comparison with
`function` therefore gave a false negative. The observer now invokes the
QBCore and ESX lookups for unused ID 65535 and expects nil. Historical
results above use the old observer and the earlier dependency versions.

The stock startup probe printed its first marker, yielded in a top-level
`Wait(1)`, then printed the second marker after the resource started.
Server chunks now start in scheduler threads. Manifests keep synchronous
execution. The startup regression tests also cover the following values
measured on 38781.

- `joaat('ADDER')` returned -1216765807. The three bytes 97, 0, 98
  returned 1528948502. The two bytes 195, 169 returned 26298542.
- `debug.getinfo(1, 'Sl')` reported a double-at resource source and a
  single-at short source. Rust exposes read-only frame metadata for
  numeric stack levels. Registry, upvalue and local variable access
  remain unavailable.
- An immediate thread returned false on completion and true on yield.
  New promises had state 0, resolved promises 3 and rejected promises 4.
  A second settlement preserved the first result.
- Table cloning retained nested references and omitted the metatable.
  Wiping preserved the table and metatable. Splitting on a set of
  delimiters retained empty fields and honored the result limit.

See [CfxLua syntax](cfxlua.md), [Node](node-runtime.md) and
[managed startup](mono-runtime.md) for the individual host contracts.
The optional Windows tests ran the pinned classic constructor twice
across a restart and rejected a modified assembly. Node tests exercised
real pma-voice mute and unmute calls, synchronous exports, Promise
completion and rejection, and cleanup with pending calls.

The resource OS table contains only time functions and a platform query.
The OS value is synthesized for Windows. No environment entry is read.
The read-only directory iterator accepts the quoted directory-listing
forms used by ox_lib, verifies the canonical path inside the calling
resource and lists at most 4096 entries. It never launches a shell.
General file handles and command execution remain unavailable.

### Repeat the integrated checks

Use the observer and loopback setup above with Node 26.14.0. Enable
`local_onesync_big` and `local_onesync_extended_ids`. Set the convars
`onesync_enableInfinity` to `1`, `inventory:framework` to `qbx` and
`inventory:versioncheck` to `false`. Configure the pinned module profile
from the Node guide for oxmysql. Use the actual bundle digest. For ESX
add the following TOML table for the 1,145,659-byte catalog.

```toml
[json_decode_bytes]
es_extended = 1200000
```

This changes only this resource's JSON decoder. The default remains
1 MiB and the configurable maximum is 2 MiB. Script source, JSON
encoding, instruction and VM memory limits are unchanged.

Use one separate directory per row. Start the observer last. The
inventory release requires ox_lib 3.36.4 or newer. In the two Qbox
cases use [ox_lib 3.36.4](https://github.com/overextended/ox/releases/download/v3.36.4/ox_lib.zip),
[ox_inventory 2.48.2](https://github.com/overextended/ox_inventory/releases/download/v2.48.2/ox_inventory.zip)
and [qbx_vehicles 1.4.2](https://github.com/Qbox-project/qbx_vehicles/tree/571282900c229a5caf75b1aff679ba4ec0456eb0).
The standalone ox_lib test still uses 3.30.6. Other source revisions
and the split between server and UI files match the earlier checks.

| Start order before framework_exports | Probe at startup and after 2 seconds |
| --- | --- |
| pma-voice | Radio channel lookup returned a table |
| oxmysql | isReady returned false |
| ox_lib | hasLoaded returned true |
| oxmysql, qb-core | GetPlayer returned nil for the absent ID |
| oxmysql, esx_lib, es_extended | Shared object returned a table and GetPlayerFromId returned nil |
| oxmysql, ox_lib, qbx_vehicles, ox_inventory, qbx_core | GetPlayersData returned a table |
| oxmysql, ox_lib, qbx_core, qbx_vehicles, ox_inventory | Items returned a table, 218 items reported |

[Integrated observer output](observations/2026-12-12/framework-integrated.txt)
contains six passing primary checks out of seven at each sample. All 23
observer lines matched between debug and release builds. The release executable
had SHA-256 `0afc2d6499167369a5a07cdab92d8217b96c7eebef32bb40651cea973ca9a216`.
No Lua file load errors were reported. Directory and module setup were part of
the fix. These runs differ from the initial dependency sets. No client
or database was attached to these isolated framework runs.

The restricted Node profile denies outbound connections. OxMySQL reported
ERR_ACCESS_DENIED and its version check failed. The connection waiter
stayed pending until provider shutdown. Pending requests to a stopping
provider fail with Node resource stopped. ESX migrations and persistent
inventory operations remain unverified. The restricted tests also logged
denied add_ace commands from the frameworks. No permissions were granted
to the resources on the live server. Full SQL callbacks, database writes,
privileged command setup and client login are outside these results.

### Local MySQL follow-up

With the dedicated database profile, the same OxMySQL bundle connected
to a temporary MySQL 8.4.13 server. The [database checks](local-mysql.md)
cover SQL callbacks, rollback and error recovery, QBCore offline saves,
ESX job loading and Qbox inventory persistence. Only the Qbox setup used
the optional MySQL DDL patch on both servers. The earlier restricted
profile remains available.

### Isolated server and voice checks

A loopback copy of the seven resources from the local setup started on
port zero with the OneSync dictionary, population, local game and voice
enabled. A final observer verified started states for mapmanager, chat,
spawnmanager, baseevents, basic-gamemode, fivem-map-hipster and example.

All nine server voice tests passed with the [Mumble audio setup](local-mumble-voice.md#two-client-mumble-audio-check).
Each of the TLS and encrypted UDP runs delivered 25 Opus packets and
24,000 decoded samples per direction. The two recovered tones measured
99.5 percent of power at 500 Hz and 98.3 percent at 1000 Hz respectively.
These were two protocol clients with generated audio. In-game microphone
capture and pma-voice radio playback were not measured.

## Resource runtime comparisons on 2026-12-12

The [marker sequences](observations/2026-12-12/runtime-extensions.txt)
matched FXServer 38781 on Windows in five release comparisons. They cover
26 markers including fixture completion, not general runtime equivalence.

| Fixture | Matched markers | Checks |
| --- | ---: | --- |
| [commonjs_probe](../tests/fixtures/commonjs_probe) | 3 | Package main, nested dependency, JSON data, module identity, a cycle and retry after a failed load |
| [mono_tick](../tests/fixtures/mono_tick) | 3 | Constructor, delayed first tick and removal at the second tick |
| [transaction_probe](../tests/fixtures/transaction_probe) | 3 | Read within a function transaction, commit, explicit rollback, external row count and cleanup |
| [recovery_probe](../tests/fixtures/recovery_probe) | 3 | Failed in-flight query followed by a successful query on the same pool |
| [mysql_probe](../tests/fixtures/mysql_probe) | 14 | Repeat of the existing SQL regression suite |

Use separate loopback instances with the same fixture directories.
Start commonjs_probe with [Node enabled](node-runtime.md) and build mono_tick
against the stock classic reference as described in [managed setup](mono-runtime.md).
For the SQL fixtures use a disposable schema and
[local OxMySQL setup](local-mysql.md). Start oxmysql first. Run one SQL
fixture at a time. The transaction probe requires the name
`fx_callback_probe` to be free.

For the recovery probe, interrupt only the isolated test user's connection
running exactly `SELECT SLEEP(8) AS fx_recovery_probe` after the connected
marker. The test administrator selected this single session from
`information_schema.processlist` by schema, user and exact query text.
The connection was terminated while the server and pool stayed running.
The next query returned 42. A preliminary check assumed that the connection
ID before the sleep must change. Stock reused a healthy pool member with the
original ID, so the final fixture checks the query results instead.
This does not test a full database restart or retrying failed writes.

### Live SQL round trip

The [client SQL fixture](../tests/fixtures/client_sql_probe) matched three
additional markers with one real GTA V Legacy 3889 client per server.
Use loopback OneSync with population off. Start oxmysql then client_sql_probe.
Include the Rust [spawn helper](../src/server/client_resources/spawn.lua)
before the client fixture in the temporary stock resource. The Rust debug
server supplied it automatically. After network session startup the client
sent a ready event. The server queried the local MySQL database with a bound
parameter. The client received 42 and acknowledged the value to the server.
A secondary client launch failed game session authentication before joining.
Both successful runs used the primary client sequentially. This checks
transport through the database callback, not a framework character login
or multiple simultaneous players.

## Package and character checks on 2026-12-12

Use the [pinned framework revisions](../tools/framework_manifests.py)
and [private local MySQL setup](local-mysql.md). The temporary server
used MySQL 8.4.13 and the verified OxMySQL 2.14.4 release. Use one fresh
schema per framework and one resource directory per dependency set.
Framework probes modify synthetic characters. Never enable the test
configuration on a shared or production server.

For ESX and QBCore the test used a real GTA V Legacy 3889 client, one
connection at a time, and the frameworks' own developer identity mode
(`sv_fxdkMode` set to `1` on both servers). Use only on isolated loopback.
This setting is not an authenticated player identity or a test of the
FxDK launcher. Enable local game, OneSync, big mode and extended IDs with
the dictionary on Rust. Use `+set onesync on` on stock, population off and
the same [spawn script](../src/server/client_resources/spawn.lua) before
the client probe. Wait for a clean join and the final marker, then close
the client and server.

### Why ESX initially rejected the client

ESX reads `GetConvar("onesync", "off")` at startup. The Rust listener
already enabled big mode but only published boolean flags, so ESX saw
`off`. The transport now supplies the mode for local game startup.
The [mode probe](../tests/fixtures/onesync_mode_probe) matched the stock
values `off`, `legacy` and `on` for disabled, fixed-slot and big mode
respectively. This compares the script-visible mode, not replication.

### Framework fixtures

* **ESX Legacy 1.16.3**. Start oxmysql, esx_lib, es_extended,
  skinchanger and [es_character_probe](../tests/fixtures/es_character_probe).
  Import es_extended.sql, [esx_identity.sql](https://github.com/esx-framework/esx_core/blob/03c3fc7cf41c91663d24b55b7989bc12e39ebc98/%5Bcore%5D/esx_identity/esx_identity.sql)
  and [esx_skin.sql](https://github.com/esx-framework/esx_core/blob/03c3fc7cf41c91663d24b55b7989bc12e39ebc98/%5Bcore%5D/esx_skin/esx_skin.sql).
  Allow migrations to finish and restart. Keep the ESX JSON limit from
  the [startup checks](#repeat-the-integrated-checks). The base schema
  lacks the identity and skin columns. The stock skinchanger resource
  completes spawn before ESX allows a final save. A stopped ox_inventory
  in this directory causes ESX to select the external bridge anyway.
  For default inventory keep that resource outside discovery.
  The fixture waits for spawn, sets bank to 8123, logs out, checks the
  row directly and requests another login in the same game session.
* **QBCore 1.3.0**. Start oxmysql, qb-core and
  [qb_character_probe](../tests/fixtures/qb_character_probe).
  Import qbcore.sql. The fixture uses the real connection source and
  creates FXTEST001, sets cash to 81, logs out and reads the saved
  character back through Login. Remove the disposable character after
  shutdown before repeating.
* **Qbox 1.24.1**. Use the [fresh MySQL patch](local-mysql.md#qbox-1241-on-mysql-84)
  and the documented ox_lib, vehicle and inventory dependencies. Start
  [qbx_character_probe](../tests/fixtures/qbx_character_probe) last.
  This separate offline check loads the synthetic character, changes
  cash from 12 to 81 through SetMoney, checks the bank remains 150 and
  removes the row. Live Qbox admission requires a verified license.
  No license was fabricated for this test.


### Node and chat checks

Run [npm_probe](../tests/fixtures/npm_probe) with the
[Node version map](node-runtime.md#node-version-selection). The seven
markers agreed with stock for both the configured Node 22.24.0 and
the default Node 26.14.0. Mapping 22 to the Node 26 binary failed before
the probe ran. The seventh marker requires the installed balanced-match 4.0.4
package and the additional lines documented in the Node guide.

For a separate chat run start oxmysql, the stock build 38781 system chat
and [system_chat_probe](../tests/fixtures/system_chat_probe) in that order.
Use the same client and spawn setup as above. The probe waits for both
the network session and the chat resource's NUI loaded callback via
`chat:init`, then calls the server chat export with a targeted message.
The client listener checks both message arguments and acknowledges delivery.
This tests initialization and network delivery. Visible rendering, keyboard
input and resource refresh still require separate checks.

[Recorded marker streams](observations/2026-12-12/packages-frameworks.txt)
include completion markers, not counts of independent test cases.

## Framework startup probes

See also the [real resource startup checks](runtime-verification.md#actual-framework-startup).

Run from the repository root in PowerShell with Python 3 and a built Rust server.

```powershell
$env:FXSERVER_RUST_BIN = (Resolve-Path target/release/fxserver-rust.exe).Path
python -B -m unittest discover -s tests -p test_framework_startup.py -v
python -B tools/framework_manifests.py -v
```

The first command after setting the executable runs three offline stacks. Without the variable the tests skip. Each stack creates a temporary resource root, strips CFX_* variables from the child environment, binds to 127.0.0.1 on port zero and sends quit on stdin. The tests require successful exit, no script load errors and one marker per expected consumer. Explicit startup order isolates the script loader from dependency resolution.

The last command independently checks seven upstream manifest SHA-256 values over HTTPS. [The manifest checker](../tools/framework_manifests.py) pins six Git revisions and the generated manifest inside the oxmysql release ZIP. It reads bytes in memory without installing or running upstream code. A changed digest requires review of both the declarations and the corresponding [original Lua probes](../tests/test_framework_startup.py).

| Reviewed manifest | Startup probe | Additional requirements seen in the manifest |
| --- | --- | --- |
| ESX es_extended 1.16.3 | Import esx_lib before the oxmysql shim and catalog bootstrap | CreateVehicleServerSetter and GetPlayerIdentifierByType native constraints |
| qb-core 1.3.0 | Load locale glob, import MySQL, call GetCoreObject from another resource | Real oxmysql provider and client UI |
| Qbox qbx_core 1.24.1 | Read qb-core provide metadata and use both shared and server imports | Server 10731+, OneSync |
| ox_lib 3.30.6 | Recursive shared and server globs, export invoked by two consumers | Server 7290+, OneSync |
| oxmysql 2.14.4 | Load lib/MySQL.lua in each consumer VM and check provider state | Server 12913+, Node 22 dist/build.js |
| ox_inventory 2.48.2 | Resolve both imports and run init.lua once on the server | Server 6116+, OneSync and built web UI |
| pma-voice 7.0.1 | Read voice_enableRadios in shared Lua before nested radio module | OneSync, JavaScript glob, Mumble clients |

On Windows on 2026-12-12 all seven digests matched and the three stacks emitted five expected markers with release executable SHA-256 `775c54bef2f284c8beaceeca39ad4688a4d5a0e236b521bbab8b385c84768ee1`. The oxmysql and esx_lib providers are Lua stand-ins. No database, JavaScript, client, voice traffic, OneSync or real framework initialization was tested. Stock FXServer 38781 comparisons remain open.
