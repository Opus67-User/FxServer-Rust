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

The Rust server has named Lua bindings for **14 of 385** canonical natives in
the startup runtime. The other 371 are pending. The live comparison below
records matches at the scenario level. Full behavioral parity remains open.

| Lua natives | Behavior covered locally |
| --- | --- |
| `GetCurrentResourceName`, `GetResourceState` | Owning resource and discovery and startup states. Runtime stop and restart transitions remain pending. |
| `IsDuplicityVersion`, `GetGameName`, `GetGameBuildNumber`, `GetHashKey` | Server identity and hash behavior, including Lua result types and conversion edge cases derived from the reference build. |
| `GetNumResources`, `GetResourceByFindIndex` | Resource enumeration and the snapshot shared across Lua VMs. Rust uses name order for its fixed startup catalog, while the reference iterates its live, unordered registry. |
| `GetConvar`, `GetConvarInt`, `GetConvarBool`, `GetConvarFloat` | Reads from configured startup variables. Console access controls, mutations, and change listeners are outside this coverage. |

The [native parity probe](../tests/fixtures/native_parity/) exercises named Lua
calls through real resource startup. The same probe can run on the pinned
stock build using the setup in the [README](../README.md#native-parity-probe).

A parity result should identify the upstream build and exercise input
conversion, return values and types, errors, side effects, and state
transitions where applicable. Native families that interact with clients,
entities, state bags, or OneSync RPC need coverage in those environments as
well as standalone tests. Hash-based invocation also needs separate coverage.
[Cfx.re resource native handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/ResourceScriptFunctions.cpp) · [Cfx.re console variable handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/ConsoleScriptFunctions.cpp)


## Live comparison on Windows

The 23-case probe ran against the original FXServer build 38781 and
FxServer-Rust at `445b518`. Both runs emitted all 23 typed results and all
three completion markers.

| Setup | Matching results | Difference |
| --- | ---: | --- |
| Default probe setup | 22 of 23 | `GetNumResources()` returned 5 on FXServer and 1 on Rust. FXServer registered `yarn`, `chat`, `monitor`, and `webpack` alongside the probe. |
| Same five names in both registries | 22 of 23 | `GetResourceByFindIndex(0)` returned `native_parity` on FXServer and `chat` on Rust. Rust sorts by name. |

The second run supplied manifest-only fixtures to Rust for the four stock
resource names. It tested enumeration with the same names. The stock resource
scripts and their behavior were outside that comparison. These results cover
specific calls and inputs from the probe.

### Expanded native probe

The extended fixture produced **45 typed results** on both servers. All **22 new
cases** matched, including integer game build results, f32 defaults and values,
metadata declaration order, case-sensitive keys, embedded NULs, and reads
from a stopped resource. The sole mismatch was the existing default registry
count difference. Stock reported six resources and Rust reported two.

The stock Windows build returned integer zero from `GetGameBuildNumber()` both
with default settings and with `sv_enforceGameBuild` set to 3258. The Rust
metadata reader parses stopped manifests on demand. Stock reads them during
discovery. Full manifest DSL compatibility, metadata refresh, and validation
of hexadecimal float rounding at extreme inputs remain open.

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
