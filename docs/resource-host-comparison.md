# Resource hosts and persistence on Windows, 2026-12-13

Compared stock Windows FXServer 38781 with local debug builds on dev. Each
count refers to ordered fixture records, including completion markers.
These runs used isolated server directories and loopback ports. No signed
client pair participated. The [earlier client runs](runtime-verification.md)
have a separate scope.

To replay the small probes, copy the resource subdirectories from each
fixture under a fresh resources directory. Keep nested groups intact. Start
the names in server.cfg order on both servers using the equivalent Rust
`start_resources` list. Keep the 38781 system resources available. Strip
console prefixes through the start of each `CHECK|` marker and compare the
remaining lines in order against expected.txt. The Lua host probe also
includes the original stock records. Use a disposable copy for writable
resources. Keep registration and database credentials outside the checkout.

## Integration replay

The [combined dev build](https://github.com/Pandatean/FxServer-Rust/commit/180307840d97300ed6a592f8749b0423f23ee24c)
includes the Node and portable menu changes from ee0abf3. The extended
Node, pending callback, Lua, mount, chat and managed event probes reproduced
the results below. The separate native parity comparator matched 63/63
cases against the saved 38781 output using the same two local resources
and stock system resources. The SQL and framework probes reproduced all
Rust markers with a 30-second limit per run. Debug and release each
passed 392 default tests, 11 optional Node tests and two managed tests.
The default suites skipped 60 tests per profile before the optional
runs. Formatting, Clippy, native inventory, six comparator tests and
the local Lua startup check also passed. The paired build, timing and
dashboard launch measurements below were taken before that integration.

## Node modules and callbacks

[Node setup](node-runtime.md) applies. Select Node 22 for the extended
probe. The Windows test used 22.23.3. Set `NODE_EXECUTABLE` for the
integration tests and run the following command.

```powershell
cargo test --locked --test resource_lifecycle node_resource_stock -- --include-ignored
```

The final paired replay on December 13 matched all 181 ordered records
from the eight [Node fixtures](node-runtime.md#stock-windows-38781-comparison),
including one completion marker each. The runs used fresh directories,
one fixture at a time. Two earlier optional tests timed out under concurrent
compilation at the existing 500 ms VM limit. Serial reruns and two further
parallel reruns of that suite passed without increasing the timeout.

The extended and pending fixtures cover the following cases.

- [node_extended](../tests/fixtures/node_extended) matched 14/14 records.
  The package uses nested conditions, a numeric condition error, a blocked
  path, array fallback, module-sync and synchronous ES module imports.
  MessagePack preserved a binary value as an ArrayBuffer with bytes
  0, 128 and 255. A Uint8Array encoded as an ordinary object. The hash of
  adder returned 3078201489 as a long and -1216765807 as an integer.
  The resource reported starting and the delayed event callback returned 42.
- [node_pending](../tests/fixtures/node_pending) matched 3/3 records.
  Lua awaited two delayed Node callback results and observed 42 and 4.

The [nested fixture](../tests/fixtures/node_nested) adds eight matching
records on Windows 38781 and Node 22.23.3. It checks the exact MessagePack
bytes of an ArrayBuffer inside a map and array, zero-length and nonempty
buffers side by side, a callback inside an export argument, callbacks in
both directions through local events, and the original function after
delivery. The bridge limits a
packet to 32,000 bytes, 512 binary paths and 512 callback references.
This covers argument trees. Cycles, callback-bearing return values and
live network delivery remain outside these checks.

The [module graph fixture](../tests/fixtures/node_graph) matched seven
observations and a completion marker on Windows 38781 and Node 22.23.3.
Direct, transitive and repeated
`require` calls on a module with top-level await raised
`ERR_REQUIRE_ASYNC_MODULE` before any side effect. Two synchronous loads of
a module containing an async function returned 42. Dynamic import from the
resource script failed with `ERR_VM_DYNAMIC_IMPORT_CALLBACK_MISSING` on both
runtimes.

The [direct script fixture](../tests/fixtures/node_direct) matched five
records including completion. All three resources reached `started`.
Only the .js file printed its marker, with module, exports and require
all reporting type function. Neither the .cjs nor the .mjs declaration
ran its file. Resolution through require remains a separate loader path.

The host checks `hasAsyncGraph()` after instantiation. On Node 22.23.3 it
uses the private `kWrap.isGraphAsync()` query on the host's VM module because
the public method is absent. This fallback depends on the Node build. If
neither method exists, the loader reports a link failure before evaluation.
Repeat the module tests when upgrading Node.

## SQL and frameworks

Follow [local SQL setup](local-mysql.md) with a fresh disposable schema
per runtime. The tests used MariaDB 11.4.13, OxMySQL 2.14.4 and Node
26.15.0 on Rust. Start oxmysql before [mysql_restart](../tests/fixtures/mysql_restart).
Set `host_disposable_sql` to 1 and `host_phase` to seed. The fixture
creates its own host_restart table. Wait for DONE, shut down the server,
keep the schema and restart with the phase set to verify. Verification
drops that table. Never point the fixture at a shared or production schema.

All six records matched. Two inserts committed a total of 42. A duplicate
key rolled back an update. A callback read 17 within its transaction
and returned false to roll back. After process restart, the total was
still 42 and row 2 held 12.

Repeat the [framework setup and probes](runtime-verification.md#package-and-character-checks-on-2026-12-12)
with separate fresh schemas and upstream SQL. The runs used the
[framework pins](../tools/framework_manifests.py), ox_lib 3.36.4,
ox_inventory 2.48.2 and qbx_vehicles 1.4.2 at
`571282900c229a5caf75b1aff679ba4ec0456eb0`. Keep the database between the
first and second start of each framework.

| Resources | Stock and Rust observations |
| --- | --- |
| pma-voice | 3/3 startup and delayed export records |
| qb-core | 4/4 through the SQL load and save completion marker |
| es_extended | 5 common records on first boot. Only Rust reached the jobs check during that run. Both produced all 7 on restart. |
| qbx_core with ox_inventory | 9/9 on each of two starts, including offline character load and save, and save and reload of two water items |

The first stock ESX migration run missed the catalog check. Qbox emitted
permission and missing optional table diagnostics. The probes do not
establish complete framework behavior, signed character admission,
concurrent players or audio delivery.

On the fc10024 integration replay one Qbox startup produced only the
first marker within ten seconds while the release build was running.
The restart produced all nine. A fresh schema with a 30-second limit
and another with the original ten-second limit after compilation both
produced all nine on each start. The cause of the one short run is
unconfirmed.

## Classic managed execution

Rebuild the host and compatibility assembly using the [Windows instructions](mono-runtime.md).
Compile [ProbeLibrary.cs and Events.cs](../tests/fixtures/mono_events)
as libraries called ProbeLibrary.dll and Events.net.dll. Reference the
first DLL and the stock classic reference when compiling the second.
Use identical resource files in both runs. Pin the entry assembly and
the dependency in TOML. Replace both hashes with the SHA-256 values of
the files you reviewed.

```toml
[managed]
host = 'C:\absolute\path\to\Host.exe'
assemblies = { mono_events = 'ENTRY_SHA256' }

[managed.dependencies.mono_events]
'ProbeLibrary.dll' = 'LIBRARY_SHA256'
```

A resource may have up to 16 local dependency filenames, each at most
1 MiB. Rust checks the bytes and creates a private directory for the
child's assembly search path. The execution-only AppDomain still
requires trusted code. The local event queue holds up to 256 events.
Rebuild both host files for the cross-resource event protocol. Classic
hosts forward local events to other running classic hosts. These packets
do not reach Lua, JavaScript or the network. The supported arguments are
null, string, Boolean, signed 32- and 64-bit integers, single and double.
Other argument types stay in the originating VM. Each event accepts up
to 64 forwarded arguments. The encoded outgoing events are capped at
32 KiB per reply and the pending input batch at 64 KiB per host.

Compile [Cross.cs](../tests/fixtures/mono_cross/Cross.cs) as Cross.net.dll
against the stock classic reference. Copy the DLL and the fixture manifest
to managed_sender and managed_receiver and pin the same digest for each.
Start the receiver first. Let the first background task complete, restart
the sender, restart again after the second reply and stop it after the
third. Wait three seconds. The ten lines matched Windows 38781 in order.
The three requests reported `GetHashKey("adder") == -1216765807`,
sender `managed_sender` with arguments sample, 21, True, and a response
from `managed_receiver` with 42. Only the uninterrupted sender reported
the delayed background result 42. The test uses Task.Run, Task.Delay
and BaseScript.Delay without a Tick handler. It covers termination of
the owning process, not general synchronization of arbitrary CLR threads.
Run `cargo test --locked managed_ -- --include-ignored` with
`FX_CLASSIC_REFERENCE` set on Windows.

The resource name, game name, library result 42, event arguments
`sample, 42, true`, 12 ticks with one delivery and completion matched
6/6. The explicit managed tests also checked traversal, replacement of
approved bytes, stop and restart during pending work and a denied file read.

Compile [Cadence.cs](../tests/fixtures/mono_cadence) against the classic
reference as Cadence.net.dll, pin it under mono_cadence and run it alone.
32 handlers each awaited Delay(10) twelve times. Each run checked for
overlap. The original loop completed in 828–844 ms on Rust. Running
the handlers before completing elapsed delays without a separate tick
deadline took 1531–1547 ms. The final implementation schedules active
managed hosts at 50 ms intervals and skips missed periods. A completed
delay allows re-entry on a subsequent tick.

| Console interval from start to DONE | Run 1 | Run 2 | Run 3 |
| --- | ---: | ---: | ---: |
| Stock 38781 | 1219 ms | 1218 ms | 1219 ms |
| Rust | 1219 ms | 1218 ms | 1203 ms |

All six runs completed 384 calls without overlap. These are elapsed
times measured while reading process output with a monotonic clock.
They include IPC and scheduling jitter.

Compile the [starter](../tests/fixtures/mono_starter) against
`v2/ref/CitizenFX.Core.dll` with `mono_rt2 'yes'`. On both servers the
resource started, the loader reported the June 30, 2026 cutoff and
skipped the assembly. The constructor never ran. Rust still requires an
enabled managed profile and approved image. This tests the expired v2
loader path only.

## Embedded Lua

[host_libraries](../tests/fixtures/host_libraries) matched 116/116 lines
on the follow-up run. The original 38781 reference is unchanged.
Compare [stock.records](../tests/fixtures/host_libraries/stock.records)
with [expected.txt](../tests/fixtures/host_libraries/expected.txt).
Run `cargo test --locked --test resource_lifecycle extended_resource_libraries`
for the Rust replay.

- MessagePack covered 15 defaults, a buffered packer with a changed
  string option, all 52 enumerated packer names, extension registration,
  binary data, clearing an extension and sentinel handling.
- JSON covered nine option changes and 21 decoder inputs including
  lone surrogates, missing digits, leading zeros and overflow.
- Equal vectors worked as table keys across constructors, arithmetic,
  swizzles and MessagePack round trips. The probe checked iteration,
  concatenation, a fallback metamethod, quaternion identity and a
  constructor error. A weak per-VM cache uses type and component bits.
  NaNs bypass the cache and signed zeros retain distinct bits.
- Reader callbacks covered numbers, non-string returns, an empty chunk,
  syntax failure, an explicit environment and a thrown error.

The first run differed on the trace record. The follow-up also matched
24/24 records from [traceback](../tests/fixtures/traceback), including
the completion marker. Replay with
`cargo test --locked --test resource_lifecycle resource_traceback_matches_stock`.
On both servers start trace_probe from the same directory name and
compare the entire ordered CHECK output. The fixture replaces each
carriage return, newline and tab with a tilde before printing.

The [formatter](../src/scripting/traceback.rs) identifies protected
calls by their VM function identities, hides the budget wrappers and
preserves the error handler's caller. Rust resumes scheduled coroutines
directly. The formatter maps that boundary to the equivalent
[38781 scheduler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/data/shared/citizen/scripting/lua/scheduler.lua#L54-L76)
frames before applying the requested stack level and deep stack elision.
The source locations of these two scheduler frames are specific to
that build. Script names, positions and tail calls come from the VM.

The comparison covered nested protected calls, a nil index diagnostic,
global aliases, text loaded with an explicit chunk name, a tail call,
deep recursion, invalid and out-of-range levels, a thread before and
after Wait and a timer callback. The text-only loader, source budget,
instruction checks and memory ceiling remain in place. The probe covers
script-visible debug.traceback output. Uncaught console errors follow a
separate path.

## Mounts and concurrent writes

[mount_overlap](../tests/fixtures/mount_overlap) matched 20/20 records.
Discover mount_a at the top level and mount_b under the second group,
then start B before A. The alias retained A's metadata, path and file
even with only B running. Its state followed A. The canonical resource
mounts opened and the alias mount did not. The tested resources, citizen,
cache, memory and file device paths did not open.

Two readers saw the overwrite with independent cursors. Another reader
could open the file. A simultaneous append, truncate, update or
SaveResourceFile failed. Closing the writer allowed append and both
readers saw the new content. Rust associates the writer with the
canonical path and releases it on close or collection.

## Builders and chat

Use a disposable writable copy of the 38781 system resources and
[build_demo](../tests/fixtures/build_demo). On stock ensure yarn,
webpack and build_demo in order. The first dependency installation
needs registry access. On Rust use Node 22.23.3 from a writable server
data directory before starting build_demo. Use the same reviewed
system scripts and installed webpack dependencies as the stock run.
In a separate cold run, start with an empty cache and a fresh copy
of yarn and webpack without node_modules. The command installed both
dependency sets and generated the same output.js as stock, with SHA-256
`0048137e2df944c55cca02cad8ebb5e73c2412d2ca9991b05bc7b6c6fa3481ec`.

```powershell
node "$repo\tools\build_resource.cjs" "$artifact\citizen\system_resources" "$PWD\resources\build_demo" webpack.config.js
if ($LASTEXITCODE) { throw 'Build failed' }
```

The [prebuild command](../tools/build_resource.cjs) verifies five pinned
files then runs the upstream builders outside the server. Configurations,
build scripts and packages execute with host permissions. Only run
trusted inputs. Use independent build caches.

Rust can now run the same builder automatically at server startup.
The following example assumes a writable isolated server data directory.
Use absolute paths to reviewed copies of the entire project and toolchain.

```toml
node_executable = 'D:\tools\node.exe'
start_resources = ['build_demo']

[trusted_builds.build_demo]
directory = 'D:\server-data\resources\build_demo'
system_resources = 'D:\artifact\citizen\system_resources'
configs = ['webpack.config.js']
```

Each configured project builds once after discovery and before the first
script starts. The directory must match the discovered resource beneath
`resources_dir`, and the ordered configuration list must match the manifest.
The server rejects redirected paths and passes only system, executable
search and temporary directory settings to the child. Review dependencies
and their install scripts as well as the configuration. The five pins
cover the builder inputs only. Keep these trees out of untrusted write
paths. An ordinary manifest, live refresh or console restart cannot
authorize another build. Restart the server to rebuild.

With the same 38781 builders, the integrated startup replay produced
three archives byte-identical to the stock captures below, including
the preserved output timestamp on the second run. The downloaded SHA-1
matched the advertisement. Both an unapproved configuration name and
the invalid JavaScript stopped Rust before the resource ran. The repaired
entry started with DEMO_73. The table describes the earlier manual run.

| Input | Both runs | SHA-256 of the 10,240-byte resource.rpf |
| --- | --- | --- |
| First build with DEMO_42 | New output | `886919b80c476169607764856cf51022449135fceaa87eac1678cea2b3ae7162` |
| Unchanged restart | Output timestamp preserved | Same as first build |
| Replace entry.js with `const = ;` | Stock build failed. Prebuild exited 1 and Rust was not launched. | No successful build |
| Repair to `console.log('DEMO_73');` with LF | Rebuilt output | `503ed0e21647651d978b96c2017f610d8330843a0baa297441b181b25d6f3967` |

Compare the stock cache/files/build_demo/resource.rpf with the Rust
download at /files/build_demo/resource.rpf after local initConnect and
getConfiguration. The Rust download matched its advertised SHA-1.
The successful archives contained the generated JavaScript.

For [chat_refresh](../tests/fixtures/chat_refresh), keep the system
resources and the local version named local. Start chat and observer,
wait four seconds, run refresh, then restart chat 800 ms later. All
5 records matched. Both selected version 1.0.0 in the started state
and could read dist/ui.html before and after the restart. This did
not test rendering or keyboard interaction.

## Portable txAdmin

Start stock FXServer and the [portable launcher](txadmin.md) separately
without a CFG, with independent temporary txData profiles, game
autostart off, loopback and an unused txAdminPort. Both reported
txAdmin 8.1.2 and served HTML containing txAdmin at / with HTTP 200.
This launch preceded the menu integration from ee0abf3. On 1803078
run `portable-setup.exe dashboard-resources` in a disposable copy
of the installation to test the combined monitor without launching
the panel. Five checks passed using build 38781 assets. Fresh setup
and upgrades from 8a4dce9, a752591 and ee0abf3 installed the expected
server and menu scripts. Repeating setup succeeded. The two older
manifests retained the previous monitor in monitor-before-menu. The
menu installation updated only the known server script. Editing the
script before setup caused rejection and left the edited bytes intact.
The installer normalizes CRLF before checking the script hashes.

The Rust admission test sent a scheduled restart notice and accepted
a local connection request. After serverShuttingDown the server returned
the shutdown reason without a token. The [monitor test](../tests/fixtures/monitor_actions.lua)
uses simulated players. It checks terminal-only initial data, warning
target, five-minute expiry, once-only delivery and acknowledgement,
disconnect cleanup and identifier-based ban removal on the next tick.
The dashboard owns persistent actions. The test did not verify an
authenticated menu, a database-backed moderation round trip, a real
scheduled shutdown or multiple signed players.
