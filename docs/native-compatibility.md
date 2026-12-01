# FXServer native compatibility

The [server native inventory](server-native-inventory.csv) records the named
Lua native surface generated for **FXServer Windows build 38781**, upstream
revision `8cbec36a01aedf659430869cddaee6ac1c949d08`. This is the build used for
coverage counts and behavior comparisons.
[Official FXServer artifact](https://runtime.fivem.net/artifacts/fivem/build_server_windows/master/38781-8cbec36a01aedf659430869cddaee6ac1c949d08/server.7z)

## Coverage

| Artifact measure | Count |
| --- | ---: |
| Canonical wrappers with distinct server invocation hashes | 385 |
| Additional Lua aliases | 4 |
| Exported Lua names, including aliases | 389 |
| Canonical wrappers with direct OneSync RPC definitions | 78 |

The upstream build uses the server code-generation target to select server and
shared declarations and incorporate the OneSync RPC definitions. The inventory
compares the monolithic Lua wrapper definitions with both the lazy Lua wrapper
ZIP and the generated TypeScript declaration names from the same artifact. This
denominator covers generated named entry points. Runtime helpers and
undocumented hashes require their own evidence and coverage.
[Server build rules](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/ext/natives/Makefile) · [API set and RPC selection](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/ext/natives/codegen.lua) · [Lua wrapper generator](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/ext/natives/codegen_out_lua.lua)

Each CSV row identifies one canonical Lua wrapper. `server_hash` is the
invocation hash used by that wrapper. The `aliases` field uses `|` as a
separator. The RPC columns record the type and original client invocation
hash for the 78 direct records in `citizen/scripting/rpc_natives.json`. The
extractor resolves each record through its generated server hash and checks the
wrapper name. A blank RPC field means the wrapper has no direct RPC record.
[RPC definitions](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/ext/natives/rpc_spec_natives.lua)

## Port status

The Rust server has named Lua bindings for **18 of 385** canonical natives in
the startup runtime. The other 367 are pending.

| Lua natives | Behavior covered locally |
| --- | --- |
| `GetCurrentResourceName`, `GetResourceState` | Owning resource, startup states, and manifest `provide` aliases. Runtime stop and restart transitions remain pending. |
| `IsDuplicityVersion`, `GetGameName`, `GetGameBuildNumber`, `GetHashKey` | Server identity, build and hash behavior, including Lua result types and conversion edge cases derived from the reference build. |
| `GetGameTimer` | Elapsed monotonic server time in integer milliseconds, shared across Lua resource VMs. |
| `GetNumResources`, `GetResourceByFindIndex` | Resource enumeration in Windows registry order and a snapshot shared across Lua VMs. |
| `GetConvar`, `GetConvarInt`, `GetConvarBool`, `GetConvarFloat` | Reads from configured startup variables. Console access controls, mutations, and change listeners are outside this coverage. |
| `GetNumResourceMetadata`, `GetResourceMetadata` | Ordered, case-sensitive metadata queries, including plural manifest entries and the associated `_extra` JSON values. |
| `GetResourcePath`, `LoadResourceFile`, `SaveResourceFile` | Physical paths, binary reads and writes, and resource-scoped write permissions with explicit startup grants. |

The [native parity probe](../tests/fixtures/native_parity/) exercises named Lua
calls through real resource startup. The same probe can run on the pinned
stock build using the [reproduction steps](#reproduce-the-native-parity-probe).

A parity result should identify the upstream build and exercise input
conversion, return values and types, errors, side effects, and state
transitions where applicable. Native families that interact with clients,
entities, state bags, or OneSync RPC need coverage in those environments as
well as standalone tests. Hash-based invocation also needs separate coverage.
[Resource native handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/ResourceScriptFunctions.cpp) · [Console variable handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/ConsoleScriptFunctions.cpp) · [Metadata and file handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/MetadataScriptFunctions.cpp)

## Script host coverage

The 385-name inventory measures generated server Lua native entry points.
The runtime facilities below have their own compatibility status.

| Facility | Reference FXServer | FxServer-Rust |
| --- | --- | --- |
| Lua resource host | CfxLua with a scheduler and per-resource script environments. | Isolated Lua 5.4 VMs execute local shared and server scripts at startup with source, memory, and instruction limits. |
| CfxLua helpers | Scheduler functions such as `Citizen.Wait`, `CreateThread` and `SetTimeout`, event registration, exports, and the `Citizen.InvokeNative` bridge. | Named Rust bindings are registered as Lua globals. The scheduler, event and export helpers, and hash invocation are pending. |
| JavaScript host | Node.js server resource runtime. | Pending. |
| C# host | Mono server resource runtime. | Pending. |

[Lua scheduler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/data/shared/citizen/scripting/lua/scheduler.lua) · [Lua native loader](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/data/shared/citizen/scripting/lua/natives_loader.lua) · [Node.js host](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-node/src/NodeScriptRuntime.cpp) · [C# host](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-mono-v2/src/MonoScriptRuntime.cpp)

## Live comparison on Windows

The Windows parity audit used the original FXServer build 38781 and the Rust
runtime with matching local resource directories. The Rust test setup included
the stock `citizen/system_resources` directory for discovery.

| Comparison | Result |
| --- | --- |
| Checked-in startup fixture | 50 of 50 typed outcomes and all completion markers matched. |
| Extended startup fixture | 39 of 39 typed outcomes matched, including full six-resource ordering, aliases, manifest metadata, path spelling, and binary file operations. |
| Registry growth | Both runtimes enumerated 73 resources in the same order. |
| Lua binding errors and coercion | 14 of 14 values and errors matched in the stock startup VM and an isolated Rust binding VM with protected calls enabled. |
| HTTP status | Public JSON values and ordering matched with the build identity, per-response checksum and stock license-derived field excluded. HTTP/1.1 GET and POST used chunked framing without a content type. Uppercase route names and suffixes were accepted. HEAD returned 200 and an empty body. |

The runtime emits the Rust build identity and derives its own checksum. Stock
can also advertise a license-derived value and redirect the root route using
Cfx registration. Stock and Rust use different HTTP HEAD framing and
connection limits. `/healthz` is a Rust extension. [Stock status routes](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/InfoHttpHandler.cpp)

The startup runtime covers local Lua scripts selected by explicit paths or
manifest globs and uses a restricted VM. Cross-resource script loading, resource
dependencies and lifecycle events, dynamic refresh, stock console commands,
additional script runtimes, client connections and synchronization remain
pending. Enumeration for identical discovery sequences uses the Windows
registry rules. Other filesystems can supply a different discovery sequence.

The Windows registry uses 64-bit FNV-1a string hashes and groups entries by
MSVC hash-table bucket iteration order. A failed manifest mount occupies a
slot during discovery and can trigger bucket growth before it is removed.
The Lua state snapshot remains shared across resource VMs, and each VM's
prepared own-state slot updates at the Lua memory limit.
[Cfx.re resource manager](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/ResourceManager.cpp) · [MSVC STL hash container](https://github.com/microsoft/STL/blob/vs-2022-17.14/stl/inc/xhash)

### Expanded typed probe

The first expansion covered 45 typed outcomes with equivalent resource
registries. The integrated 50-case fixture covers integer build number and result count, float
convar prefixes and defaults, and metadata from a stopped resource. The stock
build returned integer zero with both the default enforced game build and
`sv_enforceGameBuild 3258`. The float probe includes signed zero, NaN,
infinity, underflow, subnormal values and values on either side of a
rounding midpoint. A separate float comparison matched the 32-bit results of
15 boundary inputs, including a long hexadecimal significand.
[Console variable conversion](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/ConsoleScriptFunctions.cpp#L135-L203) · [Game build native](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/MetadataScriptFunctions.cpp#L322-L325)

### Hexadecimal convar rounding

Ten additional inputs matched FXServer 38781 bit for bit when read through
`GetConvarFloat()` with a default of 9.25. The main-branch comparison covers
normal halfway rounding, the smallest subnormal's rounding boundary, the
maximum finite value, overflow and underflow defaults, signed zero, and a long
significand with a compensating exponent. The Rust parser retains the leading
bits and a sticky bit, then rounds directly to f32.

### Game timer

The same two-resource startup probe ran through Windows FXServer 38781 and
the Rust executable. Both returned one nonnegative Lua integer per call,
accepted extra arguments, and advanced monotonically in milliseconds
within and across the two Lua VMs. The tested readings reflect each
process's own startup timeline. Rust initializes the shared monotonic clock
at its entry point. Stock initializes its clock on the first internal timer
read.
[Stock native handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/scripting-server/src/ScriptEngine.cpp#L35-L45) · [Stock server timer](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-instance/src/ServerTime.cpp)

### Local manifest script globs

Stock FXServer 38781 and Rust matched **24 of 24** Windows startup scenarios
and the order of all **108** script executions. The cases cover recursive
patterns, single-byte `?` matching, hidden files, case-sensitive wildcard
matching, literal directory lookup, path separators, repeated declarations,
shared scripts running before server scripts, and loading subsequent files
after a Lua error. Each declaration sorts and deduplicates its matching
paths by byte order. Both `**/*.lua` and `**.lua` include files directly in
the selected directory and its descendants. [Resource manifest documentation](https://docs.fivem.net/docs/scripting-reference/resource-manifest/#globbing) · [Pinned metadata implementation](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/ResourceMetaDataComponent.cpp)

Rust uses its own startup diagnostics for unmatched globs. It limits each
pattern to 4096 bytes, 4096 matches, an expansion depth of 256, and 100,000
directory entries and expansion steps combined. Directory reads and source
loading enforce canonical resource-root containment.

### Password hashing

The Windows FXServer 38781 and Rust startup probes matched the `$2a$11$`
hash format, independent salts, verification against a fixed hash, Lua
integer `1` for a match, Lua boolean `false` for a mismatch, C-string
termination, and the 72-byte bcrypt input boundary. Verification accepts
`$2a$`, `$2b$`, and `$2y$`. The tests also cover the pinned build's handling
of null arguments, invalid work factors, malformed salts, and malformed
digests. [Password native handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/PasswordScriptFunctions.cpp)

### Startup status and convar setters

`SetGameType`, `SetMapName`, `EnableEnhancedHostSupport`, `SetConvar`, and
`SetConvarServerInfo` update the shared startup state. Stock FXServer 38781
and Rust matched 22 Lua observations and the selected `/dynamic.json` and
`/info.json` fields. The cases cover a second resource reading the same
values, server-info visibility, string coercion, NUL truncation, binary
values, and the single boolean `false` returned by each setter. Protected
stock calls and native unit tests also cover null argument errors. A separate
12-case probe matched the boolean and integral convar assignment forms.

The HTTP status is serialized after startup scripts finish. Replication,
listeners, and changes made from post-startup callbacks require the live
console and resource runtime. [Server resource native handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerResources.cpp)

### Resource key-value storage

All 15 inventoried resource KVP bindings are available at Lua startup.
The Windows comparison with FXServer 38781 matched 55 observations across
typed reads and writes, NUL termination and binary values, missing keys,
deletion, iterator snapshots and slot reuse, cross-resource isolation,
and reopening flushed values in a second server process. The numeric
cases include integer and float argument slots, integral float storage,
and negative-zero normalization. [Server KVP handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerKVScriptFunctions.cpp) · [Pinned MessagePack float encoder](https://github.com/msgpack/msgpack-c/blob/8824c626b4c05698ec94ed77ababd64457f5574e/include/msgpack/v1/pack.hpp#L1055-L1073)

Rust opens an SQLite database on the first KVP operation, in
`db/<sv_kvsName>/kvp.sqlite3` relative to the server configuration directory.
The startup probe confirmed that a Lua assignment before the first KVP call
selects the database and that later assignments keep the open database.
The running server owns that database exclusively for the lifetime of the
KVP store, following stock's single-owner database model. Maintenance with
a separate SQLite connection requires a stopped server. The bounded read
cache is shared by the resource VMs and invalidates the affected key after
a successful write or deletion, including the no-sync variants.
The store also reuses the most recent small prefix snapshot across search
handles. A write or deletion under that prefix invalidates the cached
snapshot for the next search. Open handles continue to enumerate the keys
captured when they were opened.
Small no-sync writes and deletes append one checksummed record to
`kvp.redo-v1` in the same directory. The OS receives the record before the
native returns. Reads and new prefix searches include pending changes.
An explicit flush synchronizes the journal file before returning. SQLite
uses FULL synchronization for its own commits. The journal holds up to
1 MiB. A full journal, a synchronous mutation or an orderly shutdown applies pending keys in one
SQLite transaction. Records larger than the journal limit go straight to
SQLite after pending records are committed. On reopen, complete records
are replayed and an incomplete trailing record is discarded. A complete
record with an invalid checksum reports an error. After an interrupted
shutdown, keep the whole database directory together and run this version
once before opening it with an older release or SQLite maintenance tool.

The [recovery probe](../tests/kvp_recovery/probe.lua) matched 13
observations over three launches of each server. Set `recovery_phase` to
1, 2 and 3 on successive launches of the same server directory. Terminate
the process after each `KVP_RECOVERY_DONE_<phase>` marker. Both servers
recovered an unflushed insert, overwrite and deletion with the same
types and enumeration order. They also agreed after a synchronous
overwrite, a flushed delete and a later unflushed insert. Each of 2,000
distinct integers written before the flush was checked after process
termination and restart, yielding a checksum of 2,001,000. The updated
Rust release passed the same restart sequence with its first phase run
by the previous SQLite-based release. Power loss and live resource restart
remain untested. Existing stock RocksDB files require a separate migration.

### Startup native hash dispatch

`Citizen.InvokeNative` exposes all 40 startup natives by their pinned hashes.
The dispatcher uses the same implementations as named Lua calls. It
recognizes `ResultAsInteger`, `ResultAsLong`,
`ResultAsFloat`, `ResultAsString`, and `ReturnResultAnyway`.

The dispatcher checks eligible fixed-arity calls on the Lua C stack, with
or without a trailing result marker. Its registry key encodes the 32-bit
native hash, argument shape, and result mode. Without a marker, the low
32 bits of the result yield a signed Lua integer when nonzero and boolean
`false` when zero. Float results use their single-precision bit pattern.
A non-null string result yields `0x7fedcafe`. Other call shapes use the
general Lua dispatcher. String arguments in the tested raw hash,
console-variable and resource-state calls bypass Lua string `__tostring`,
matching stock. The named wrappers retain their normal conversion.

The Windows FXServer 38781 comparison matched all 56 recorded startup
observations. It covered Lua result types and counts, default return slots,
string arguments and nulls, `__data` conversion, shared resource state, and
unknown hashes. The markerless cases include negative and zero convars,
integer truncation, signed float zero, string hits and misses, an extra
argument, and a table with a protected metatable. The probe also checks
a result marker placed before the arguments. Rust tests check five
additional errors against stock messages. [Native argument and result handling](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/include/ScriptInvoker.h) · [Lua invoker](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-lua/src/LuaScriptNatives.cpp)

```sh
cargo run --locked -- tests/native-invoke.toml
```

To compare with stock, copy `tests/native_invoke/hash_probe` into its
resources directory. Set `mixed` to `-17suffix` and `decimal` to `1.25`
before `ensure hash_probe`, then compare the `HASH-PROBE` records.

The extended probe covers the 27 additional hashes. Its 58 recorded
observations matched between Windows FXServer 38781 and the Rust release
build. It checks metadata and paths, binary resource file round trips,
convar and status setters, typed KVP operations and result coercion, and
bcrypt hashing and verification. In a separate observation, stock crashed
when a completed KVP search handle was reused after closing it. Rust returns
`nil` for a closed handle. The shared probe ends iteration after closing
the handle.

Run `cargo test --locked invokes_startup_mutations_and_reads_by_hash` for
the isolated Rust test. To compare both executables, copy
`tests/native_invoke/hash_extended_probe` into the resources directory of
each temporary server instance. Run `ensure hash_extended_probe` on stock
and set `start_resources = ["hash_extended_probe"]` in the Rust instance's
TOML configuration. Compare the `HASH-EXTRA` rows and check that both runs
emit `HASH_EXTENDED_DONE`. The probe writes a file and resource KVP data
inside each test instance.

Output pointers, vector and object results, and dispatch for the other native
families are tracked in the [roadmap](../TODO.md).

## Reproduce the native parity probe

The [native parity probe](../tests/fixtures/native_parity/) exercises server
identity, hashing, resource enumeration, resource metadata, and console
variable reads.

```sh
cargo run --locked -- tests/native-parity.toml
```

For the same probe on stock FXServer build 38781, place `native_parity` and
`native_parity_stopped` in its resources directory. Run the following server
commands in order.

```text
set fxserver_rust_parity_value "-17suffix"
set parity_decimal "  -12.5suffix"
set parity_hex "0x1.8p+2suffix"
set parity_hex_invalid "0x"
set parity_hex_negative_zero "-0x.z"
set parity_hex_above_midpoint "0x1.00000100000000000001p0"
set parity_hex_below_midpoint "0x1.000002ffffffffffffffp0"
set parity_underflow "1e-60"
set parity_subnormal "1e-44"
set parity_overflow "1e80"
set parity_nan "NaN(payload)"
set parity_infinity "-Infinitytail"
ensure native_parity
```

Capture each server's console output as a separate UTF-8 log. For a matched
registry, create a temporary Rust data directory with `native_parity` and
`native_parity_stopped` inside `resources` and copy the reference build's
`citizen/system_resources` directory alongside `resources`. Copy
`tests/native-parity.toml` there, change its `resources_dir` to `"resources"`,
and pass that copy as the Rust server's configuration path. The probe logs
the Lua type and value of each scenario. It encodes
string values as hexadecimal bytes so their content survives console logging.

```sh
python tools/native_parity.py stock.log rust.log
```

## Verify or regenerate

Use Python 3.11 or newer. The offline check verifies the checked-in snapshot
against its SHA-256 checksum.

```sh
python tools/native_inventory.py
```

For a source check, download the linked `server.7z` and pass its local path.
The extractor checks the archive and four member checksums before comparing
the regenerated CSV. It reads the members as data.

```sh
python tools/native_inventory.py --archive path/to/server.7z
```

Use `--write` with `--archive` to recreate the same snapshot. The archive
commands require a `tar` implementation that reads 7z, such as the one bundled
with Windows. On systems using GNU tar by default, select libarchive with
`--tar bsdtar`.

| File | SHA-256 |
| --- | --- |
| `server.7z` | `f135fd055d1fc1a430a5278378591a0499030c527fdf190beef688da78b94624` |
| `server-native-inventory.csv` (UTF-8 with LF) | `3f928edee1368f6fad253c00fbf91a08c03c4f27ab1561ba91353d18303bf9f6` |
