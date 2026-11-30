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
stock build using the setup in the [README](../README.md#native-parity-probe).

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

## Bundled system resources

The Windows 38781 artifact ships four resources under
`citizen/system_resources`. A server launched with `+exec` scans the instance's
`resources` directory first and then its bundled system directory. The extended
stock parity run enumerated all four and reported startup for its two local
fixtures.
[Windows packaging](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/tools/ci/psm1/cfxPackServer.psm1#L17-L20) · [Registry scan](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerResources.cpp#L159-L171)

| Resource | Role | Stock startup |
| --- | --- | --- |
| `chat` | Baseline in-game NUI chat with client and server Lua scripts. | Starts on a resource request such as `ensure chat`. The scan selects bundled `chat` by default and selects local `chat` when `resources_useSystemChat` is false. [Chat manifest](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/ext/system-resources/resources/chat/fxmanifest.lua) · [Scan filters](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerResourceList.cpp#L37-L100) |
| `monitor` | txAdmin 8.1.2, the web and in-game server management platform. | For normal launches without `+exec`, the launcher selects the dedicated monitor component, which sets `monitorMode` and starts the bundled resource directly. For the game-server launch, the presence of `txAdminServerMode` in the global console context triggers `start monitor` before the configured command list executes. [Pinned txAdmin artifact](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/ext/system-resources/manifest.json) · [Launcher](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/server/launcher/src/Server.cpp#L53-L63) · [Dedicated monitor](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-monitor/src/MonitorInstance.cpp#L199-L203) · [Monitor startup](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-monitor/src/MonitorInstance.cpp#L275-L291) · [Game-server startup](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-main/src/ServerInstance.cpp#L230-L255) |
| `yarn` | Registers a JavaScript build task that installs a resource's `package.json` dependencies when the installation marker is missing or stale. | Starts on a resource request or as a manifest dependency, including when `webpack` starts. [Yarn build task](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/ext/system-resources/resources/yarn/yarn_builder.js) |
| `webpack` | Registers a JavaScript build task that builds assets identified by `webpack_config` metadata. | Starts on a resource request or as a manifest dependency. Its manifest declares `yarn`, which the dependency loader starts first. [Webpack build task](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/ext/system-resources/resources/webpack/webpack_builder.js) · [Webpack manifest](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/ext/system-resources/resources/webpack/fxmanifest.lua) · [Dependency loader](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/ResourceDependencyLoader.cpp#L25-L88) |

The bundled `monitor/entrypoint.js` loads the txAdmin dashboard when
`monitorMode` is `true` and loads the game server's heap reporter when
`txAdminServerMode` is `true`. The startup trigger in the game-server source
checks for the entry's presence. The scan reserves `yarn` and `webpack` for the
system directory, and their registered build tasks can run when a resource
starts.
[Scan filters](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerResourceList.cpp#L83-L101) · [Resource build tasks](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ResourceBuildTasks.cpp#L171-L199)

FxServer-Rust discovers these manifests when the supplied resource directory
has a sibling `citizen` directory containing `system_resources`. It applies the
same chat selection and builder name filters. The Windows comparison covers ordinary
discovery with the externally supplied stock files. Distribution of the
bundled assets, txAdmin startup modes, chat with a connected client, and
dependency-driven startup and JavaScript builds remain pending.
[Rust discovery](../src/resources.rs) · [Rust startup](../src/scripting/mod.rs)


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
