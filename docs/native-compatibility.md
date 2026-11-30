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

The Rust server has named Lua bindings for **17 of 385** canonical natives in
the startup runtime. The other 368 are pending.

| Lua natives | Behavior covered locally |
| --- | --- |
| `GetCurrentResourceName`, `GetResourceState` | Owning resource, startup states, and manifest `provide` aliases. Runtime stop and restart transitions remain pending. |
| `IsDuplicityVersion`, `GetGameName`, `GetGameBuildNumber`, `GetHashKey` | Server identity and hash behavior, including Lua result types and conversion edge cases derived from the reference build. |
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


## Live comparison on Windows

The Windows parity audit used the original FXServer build 38781 and the Rust
runtime with matching local resource directories. The Rust test setup included
the stock `citizen/system_resources` directory for discovery.

| Comparison | Result |
| --- | --- |
| Checked-in startup fixture | 23 of 23 typed outcomes and all completion markers matched. |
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

The expanded Lua fixture matched all **45 of 45** typed cases on stock FXServer
38781 and the Rust integration build with matching local fixtures and the stock
system resource directory. The 22 added cases cover the game-build return type
and count, float convar conversion and defaults, and resource metadata
including lookup of a stopped resource. Stock returned integer zero from
GetGameBuildNumber with the default settings and with the enforced build
set to 3258. Further convar and manifest edge cases remain open.

### Hexadecimal convar rounding

Ten additional inputs matched FXServer 38781 bit for bit when read through
`GetConvarFloat()` with a default of 9.25. The cases cover normal halfway
rounding, the smallest subnormal's rounding boundary, the maximum finite
value, overflow and underflow defaults, signed zero, and a long significand
with a compensating exponent. The Rust parser retains the leading bits and a
sticky bit, then rounds directly to f32.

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
